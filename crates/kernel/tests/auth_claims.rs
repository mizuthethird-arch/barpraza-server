//! The identity that the gateway layer puts into the extensions of a request.

#[allow(dead_code)] // Each test program uses only a part of these.
#[path = "auth_tools/app.rs"]
mod app;
#[allow(dead_code)]
mod auth_tools;
#[allow(dead_code)]
mod http_tools;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use app::{Ended, Runs, auth, fault, get_with_cookie, request, service};
use auth_tools::{Mode, Source, TestKey, assert_no_faults, staff_with};
use axum::Router;
use axum::extract::Request;
use axum::middleware::{Next, from_fn};
use http_tools::{run, send};
use kernel::auth::Auth;
use serde_json::json;
use tokio::task::JoinSet;

/// What the gateway does: it checks the staff cookie and keeps the identity for the guards.
fn behind_a_gateway(routes: Router, auth: Arc<Auth>) -> Router {
    routes.layer(from_fn(move |mut request: Request, next: Next| {
        let auth = auth.clone();
        async move {
            if let Ok(identity) = auth.staff(request.headers()).await {
                request.extensions_mut().insert(identity);
            }
            next.run(request).await
        }
    }))
}

#[test]
fn an_identity_in_the_extensions_passes_and_the_same_claims_in_a_header_do_not() {
    run("silent", async {
        let key = TestKey::new("key-1");
        let gateway = auth(&Source::new(&[&key]), Arc::<Ended>::default(), "test");
        // The service itself cannot check a token: whoever comes in has the identity from the
        // gateway.
        let source = Source::new(&[]);
        source.set(Mode::Down, Vec::new());
        let inner = auth(&source, Arc::<Ended>::default(), "test");
        let runs = Runs::default();
        let app = service(
            Some(inner),
            behind_a_gateway(runs.routes(), gateway.clone()),
        );

        let claims = staff_with(json!({ "sid": "s1" }));
        let staff = format!("bp_s_at={}", key.token(&claims));
        let without = staff_with(json!({ "permissions": [] }));
        let without = format!("bp_s_at={}", key.token(&without));
        let mut faults = Vec::new();
        for (path, cookie, status) in [
            ("/orders", &staff, 200),
            ("/any-staff", &staff, 200),
            ("/orders", &without, 403),
            ("/any-staff", &without, 200),
        ] {
            let answer = get_with_cookie(&app, path, cookie).await;
            faults.extend(fault(path, &answer, status));
        }
        if source.reads() > 0 {
            faults.push("the guard checked the token again".to_string());
        }

        let ran = runs.count();
        let claims = claims.to_string();
        for header in ["x-bp-identity", "identity", "x-identity"] {
            let answer = send(&app, request("/orders", &[(header, &claims)])).await;
            faults.extend(fault(header, &answer, 401));
        }
        if runs.count() > ran {
            faults.push("a header opened the route".to_string());
        }

        // A staff member is no customer. Who is both at once comes in with the customer cookie.
        let inner = auth(&Source::new(&[&key]), Arc::<Ended>::default(), "test");
        let app = service(Some(inner), behind_a_gateway(runs.routes(), gateway));
        let customer = key.token(&staff_with(
            json!({ "aud": "customer", "sub": "customer-1" }),
        ));
        let both = format!("{staff}; bp_c_at={customer}");
        let answer = get_with_cookie(&app, "/me", &staff).await;
        faults.extend(fault("staff as a customer", &answer, 401));
        let answer = get_with_cookie(&app, "/me", &both).await;
        faults.extend(fault("staff and customer", &answer, 200));
        if answer.json()["id"] != "customer-1" {
            faults.push(format!("staff and customer: {}", answer.text));
        }
        assert_no_faults(&faults);
    });
}

#[test]
fn a_token_is_checked_once_for_each_request() {
    run("silent", async {
        let key = TestKey::new("key-1");
        let token = key.token(&staff_with(json!({ "sid": "s1" })));
        let cookie = format!("bp_s_at={token}");
        let mut faults = Vec::new();
        for has_gateway in [true, false] {
            // Each check of a token asks this list once.
            let ended = Arc::new(Ended::default());
            let source = Source::new(&[&key]);
            let auth = auth(&source, ended.clone(), "test");
            let mut routes = Runs::default().routes();
            if has_gateway {
                routes = behind_a_gateway(routes, auth.clone());
            }
            let app = service(Some(auth), routes);
            for number in 1..=3 {
                let answer = get_with_cookie(&app, "/orders", &cookie).await;
                faults.extend(fault("a good token", &answer, 200));
                let asked = ended.asked.load(Ordering::SeqCst);
                if asked != number {
                    faults.push(format!(
                        "gateway: {has_gateway}: {asked} checks for {number} requests"
                    ));
                }
            }
            if source.reads() != 1 {
                faults.push(format!("{} reads of the keys", source.reads()));
            }
        }
        assert_no_faults(&faults);
    });
}

#[test]
fn two_sessions_of_one_owner_keep_their_own_permissions() {
    run("silent", async {
        let key = TestKey::new("key-1");
        let owner = |session: &str, permissions: &[&str]| {
            let claims = json!({ "role": "owner", "sid": session, "permissions": permissions });
            format!("bp_s_at={}", key.token(&staff_with(claims)))
        };
        let all = owner("full", &["orders.view", "stock.view"]);
        let pin = owner("pin", &["stock.view"]);
        let mut faults = Vec::new();
        for has_gateway in [true, false] {
            for order in [[(&all, 200), (&pin, 403)], [(&pin, 403), (&all, 200)]] {
                // A new service, so that it has seen nobody before.
                let auth = auth(&Source::new(&[&key]), Arc::<Ended>::default(), "test");
                let mut routes = Runs::default().routes();
                if has_gateway {
                    routes = behind_a_gateway(routes, auth.clone());
                }
                let app = service(Some(auth), routes);
                for (cookie, status) in [order, order].concat() {
                    let answer = get_with_cookie(&app, "/orders", cookie).await;
                    let name = format!("gateway: {has_gateway}, one after the other");
                    faults.extend(fault(&name, &answer, status));
                }

                // All at the same moment: each route reads the identity of its own request.
                let mut requests = JoinSet::new();
                for _ in 0..10 {
                    for (cookie, session) in [(&all, "full"), (&pin, "pin")] {
                        let (app, cookie) = (app.clone(), cookie.clone());
                        requests.spawn(async move {
                            let answer = get_with_cookie(&app, "/any-staff", &cookie).await;
                            (session, answer.json()["session_id"].clone())
                        });
                    }
                }
                let mut answers = requests.join_all().await;
                answers.retain(|(session, got)| got != session);
                if !answers.is_empty() {
                    faults.push(format!("gateway: {has_gateway}, at once: {answers:?}"));
                }
            }
        }
        assert_no_faults(&faults);
    });
}
