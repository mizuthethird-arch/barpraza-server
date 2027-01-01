//! The router that every module starts from.

use std::net::IpAddr;
use std::sync::Arc;

use axum::Router;
use axum::http::Extensions;

use crate::config::TrustProxy;

/// Asks a dependency if it answers. An error is `false`.
type Ping = Arc<dyn Fn() -> Box<dyn Future<Output = bool> + Send + Unpin> + Send + Sync>;

/// What a service needs for its shared routes.
pub struct ServiceOptions {
    _ping: Ping,
    _ping_bus: Option<Ping>,
    _trust_proxy: TrustProxy,
}

impl ServiceOptions {
    /// Without a bus and with one trusted proxy. `ping` answers true when the database does.
    pub fn new<F>(ping: impl Fn() -> F + Send + Sync + 'static) -> Self
    where
        F: Future<Output = bool> + Send + 'static,
    {
        Self {
            _ping: boxed(ping),
            _ping_bus: None,
            _trust_proxy: TrustProxy::Hops(1),
        }
    }

    /// `/readyz` asks the bus too, after the database said yes.
    pub fn ping_bus<F>(mut self, ping: impl Fn() -> F + Send + Sync + 'static) -> Self
    where
        F: Future<Output = bool> + Send + 'static,
    {
        self._ping_bus = Some(boxed(ping));
        self
    }

    pub fn trust_proxy(mut self, trust_proxy: TrustProxy) -> Self {
        self._trust_proxy = trust_proxy;
        self
    }
}

fn boxed<F>(ping: impl Fn() -> F + Send + Sync + 'static) -> Ping
where
    F: Future<Output = bool> + Send + 'static,
{
    Arc::new(move || Box::new(Box::pin(ping())))
}

/// Puts the shared layers and the health routes around `routes`.
pub fn create_service(_options: ServiceOptions, _routes: Router) -> Router {
    Router::new()
}

/// The address of the caller, behind the trusted proxies. None without the address of the
/// connection, which `into_make_service_with_connect_info::<SocketAddr>()` gives.
pub fn client_ip(_extensions: &Extensions) -> Option<IpAddr> {
    None
}
