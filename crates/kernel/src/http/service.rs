//! The router that every module starts from.

use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use axum::extract::{ConnectInfo, Request};
use axum::http::{Extensions, HeaderMap, StatusCode, header};
use axum::middleware::{from_fn, from_fn_with_state, map_request, map_response};
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Json, Router};
use serde_json::{Value, json};

use super::json_body::read_json_body;
use super::run_to_end::{RunningRequests, run_to_end};
use crate::auth::Auth;
use crate::config::TrustProxy;
use crate::error::not_found_handler;
use crate::logging::request_log;
use crate::workers::{Workers, lock};

/// Asks a dependency if it answers. An error is `false`.
type Ping = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = bool> + Send>> + Send + Sync>;

/// What a service needs for its shared routes.
pub struct ServiceOptions {
    ping: Ping,
    ping_bus: Option<Ping>,
    trust_proxy: TrustProxy,
    auth: Option<Arc<Auth>>,
    running_requests: RunningRequests,
}

impl ServiceOptions {
    /// Without a bus and with one trusted proxy. `ping` answers true when the database does.
    pub fn new<F>(ping: impl Fn() -> F + Send + Sync + 'static) -> Self
    where
        F: Future<Output = bool> + Send + 'static,
    {
        Self {
            ping: boxed(ping),
            ping_bus: None,
            trust_proxy: TrustProxy::Hops(1),
            auth: None,
            running_requests: RunningRequests::new(),
        }
    }

    /// `/readyz` asks the bus too, after the database said yes.
    pub fn ping_bus<F>(mut self, ping: impl Fn() -> F + Send + Sync + 'static) -> Self
    where
        F: Future<Output = bool> + Send + 'static,
    {
        self.ping_bus = Some(boxed(ping));
        self
    }

    pub fn trust_proxy(mut self, trust_proxy: TrustProxy) -> Self {
        self.trust_proxy = trust_proxy;
        self
    }

    /// For the guards `RequireStaff` and `RequireCustomer`. Without it they answer 500. It is
    /// shared, so that a gateway layer can use the same one.
    pub fn auth(mut self, auth: Arc<Auth>) -> Self {
        self.auth = Some(auth);
        self
    }

    /// Counts the requests of this router that run to their end. Without it the router has a counter
    /// of its own, and the shutdown does not know it.
    pub fn running_requests(mut self, running_requests: RunningRequests) -> Self {
        self.running_requests = running_requests;
        self
    }
}

fn boxed<F>(ping: impl Fn() -> F + Send + Sync + 'static) -> Ping
where
    F: Future<Output = bool> + Send + 'static,
{
    Arc::new(move || Box::pin(ping()))
}

/// Puts the shared layers and the health routes around `routes`. `/readyz` asks the database, the bus
/// and then the workers of this process.
pub fn create_service(options: ServiceOptions, routes: Router) -> Router {
    let ServiceOptions {
        ping,
        ping_bus,
        trust_proxy,
        auth,
        running_requests,
    } = options;
    let trust_proxy = Arc::new(trust_proxy);
    let routes = match auth {
        // The guards take it from the extensions of the request.
        Some(auth) => routes.layer(Extension(auth)),
        None => routes,
    };

    let known_stopped = Arc::new(Mutex::new(Vec::new()));
    let service = Router::new()
        .route("/healthz", get(healthz))
        .route("/api/health-check", get(healthz))
        .route(
            "/readyz",
            get(move || readyz(ping, ping_bus, known_stopped)),
        )
        .merge(routes)
        // It reaches only the routes that are there already.
        .method_not_allowed_fallback(not_found_handler)
        .fallback(not_found_handler)
        // The last layer is the outermost one. A JSON body is read first: a caller that leaves
        // in the middle of it has asked for nothing yet.
        .layer(from_fn_with_state(running_requests, run_to_end))
        .layer(from_fn(read_json_body))
        .layer(map_request(move |request| {
            let trust_proxy = trust_proxy.clone();
            async move { with_client_ip(request, &trust_proxy) }
        }))
        .layer(from_fn(request_log));

    // axum adds `Allow` to a 404 for another method after all layers of the router have run. So a
    // second router around it takes the header away.
    Router::new()
        .fallback_service(service)
        .layer(map_response(without_allow_on_404))
}

/// On a 404 the header would show that the path exists. Every other answer keeps its own.
async fn without_allow_on_404(mut response: Response) -> Response {
    if response.status() == StatusCode::NOT_FOUND {
        response.headers_mut().remove(header::ALLOW);
    }
    response
}

async fn healthz() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

async fn readyz(
    ping: Ping,
    ping_bus: Option<Ping>,
    known_stopped: Arc<Mutex<Vec<String>>>,
) -> (StatusCode, Json<Value>) {
    let is_ready = ping().await
        && match ping_bus {
            Some(ping_bus) => ping_bus().await,
            None => true,
        }
        && all_workers_run(&known_stopped);
    let (status, text) = if is_ready {
        (StatusCode::OK, "ok")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "unavailable")
    };
    (status, Json(json!({ "status": text })))
}

/// Logs the names of the stopped workers, but only when they are not those of the last question in
/// `known`: a health check asks every few seconds.
fn all_workers_run(known: &Mutex<Vec<String>>) -> bool {
    // Locked before the list is read, so that two questions at once do not log one change twice.
    let mut known = lock(known);
    let stopped = Workers::stopped();
    if *known != stopped {
        if stopped.is_empty() {
            tracing::info!("all workers run again");
        } else {
            tracing::warn!(workers = ?stopped, "workers are stopped");
        }
        known.clone_from(&stopped);
    }
    stopped.is_empty()
}

#[derive(Clone)]
struct ClientIp(IpAddr);

/// The address of the caller, behind the trusted proxies. None without the address of the
/// connection, which `into_make_service_with_connect_info::<SocketAddr>()` gives.
pub fn client_ip(extensions: &Extensions) -> Option<IpAddr> {
    extensions.get::<ClientIp>().map(|client| client.0)
}

fn with_client_ip(mut request: Request, trust_proxy: &TrustProxy) -> Request {
    let connection = request.extensions().get::<ConnectInfo<SocketAddr>>();
    if let Some(ConnectInfo(connection)) = connection {
        let client = find_client(connection.ip(), request.headers(), trust_proxy);
        request.extensions_mut().insert(ClientIp(client));
    }
    request
}

/// Goes from the connection through `X-Forwarded-For` from the right, as long as the address in
/// hand is a trusted proxy. What stands further left is only a claim of the caller.
fn find_client(connection: IpAddr, headers: &HeaderMap, trust_proxy: &TrustProxy) -> IpAddr {
    let mut client = connection.to_canonical();
    for (hop, forwarded) in (0..).zip(forwarded_addresses(headers)) {
        let is_trusted = match trust_proxy {
            TrustProxy::Hops(hops) => hop < *hops,
            TrustProxy::Addresses(ranges) => ranges.iter().any(|range| is_in(client, range)),
        };
        if !is_trusted {
            break;
        }
        client = forwarded;
    }
    client
}

/// The addresses of all `X-Forwarded-For` headers from the right, up to the first entry that is
/// no address.
fn forwarded_addresses(headers: &HeaderMap) -> impl Iterator<Item = IpAddr> {
    headers
        .get_all("x-forwarded-for")
        .iter()
        .rev()
        .flat_map(|value| value.as_bytes().rsplit(|byte| *byte == b','))
        .map_while(|entry| {
            let address: IpAddr = str::from_utf8(entry).ok()?.trim().parse().ok()?;
            // `::ffff:10.0.0.1` is 10.0.0.1: one caller has one address.
            Some(address.to_canonical())
        })
}

/// `range` is an address or a CIDR range. The config has checked it; a wrong one holds nobody.
fn is_in(address: IpAddr, range: &str) -> bool {
    let (start, length) = match range.split_once('/') {
        Some((start, length)) => (start, Some(length)),
        None => (range, None),
    };
    let Ok(start) = start.parse::<IpAddr>() else {
        return false;
    };
    let bits: u32 = if start.is_ipv4() { 32 } else { 128 };
    let length = length.map_or(Ok(bits), str::parse);
    let Some(free_bits) = length.ok().and_then(|length| bits.checked_sub(length)) else {
        return false;
    };
    let difference = as_number(address) ^ as_number(start);
    // The shift gives None when all 128 bits are free: every address is in that range.
    difference.checked_shr(free_bits).unwrap_or(0) == 0
}

/// IPv4 in its IPv6 form, so that both kinds can be compared.
fn as_number(address: IpAddr) -> u128 {
    match address {
        IpAddr::V4(address) => address.to_ipv6_mapped().to_bits(),
        IpAddr::V6(address) => address.to_bits(),
    }
}
