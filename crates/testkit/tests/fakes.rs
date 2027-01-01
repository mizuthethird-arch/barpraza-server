//! The fakes of the ports: first the part that they share, then each fake once.
//! How a fake gets its test: one `check.call` for each method of its trait.

use std::sync::Arc;

use contracts::ports::catalog::{CatalogPort, Locale};
use contracts::ports::identity::IdentityPort;
use contracts::ports::ordering::{NextStatus, OrderingPort};
use contracts::ports::payments::{PaymentsPort, SaleMethod};
use contracts::ports::venue::VenuePort;
use contracts::ports::{PortError, PortFuture};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use testkit::fakes::catalog::FakeCatalog;
use testkit::fakes::identity::FakeIdentity;
use testkit::fakes::ordering::FakeOrdering;
use testkit::fakes::payments::FakePayments;
use testkit::fakes::venue::FakeVenue;
use testkit::fakes::{Call, FakeCalls};
use time::macros::datetime;

// The shared part

#[tokio::test]
async fn the_answers_of_a_method_come_in_the_prepared_order() {
    let calls = FakeCalls::default();
    calls.prepare("find", Ok("first"));
    calls.prepare("count", Ok(7));
    calls.prepare::<String>("find", Err(PortError::NotFound));
    calls.prepare::<String>("find", Err(refused("split_open")));
    calls.prepare::<String>("find", Err(PortError::Unavailable));
    calls.prepare("find", Ok("last"));

    let mut answers = Vec::new();
    for id in ["a", "b", "c", "d", "e"] {
        answers.push(ask(&calls, id).await);
    }

    let wanted = [
        text("first"),
        Err(PortError::NotFound),
        Err(refused("split_open")),
        Err(PortError::Unavailable),
        text("last"),
    ];
    assert_eq!(answers, wanted);
    // The other method still has its own answer.
    assert_eq!(calls.answer::<u64>("count", json!({})).await, Ok(7));
}

#[tokio::test]
async fn nothing_is_an_answer_too() {
    let calls = FakeCalls::default();
    calls.prepare("cancel", Ok(()));
    calls.prepare::<Option<String>>("find", Ok(None));

    assert_eq!(calls.answer::<()>("cancel", json!({})).await, Ok(()));
    let found = calls.answer::<Option<String>>("find", json!({})).await;
    assert_eq!(found, Ok(None));
}

#[tokio::test]
async fn a_call_without_a_prepared_answer_is_unavailable() {
    let calls = FakeCalls::default();
    assert_eq!(ask(&calls, "a").await, Err(PortError::Unavailable));
    calls.prepare("find", Ok("first"));
    assert_eq!(ask(&calls, "a").await, text("first"));
    // The same call again gets no answer twice.
    assert_eq!(ask(&calls, "a").await, Err(PortError::Unavailable));
}

#[tokio::test]
async fn each_call_is_recorded_in_order_with_or_without_an_answer() {
    let calls = FakeCalls::default();
    calls.prepare("find", Ok("first"));

    let _ = ask(&calls, "b").await;
    let _ = calls.answer::<u64>("count", json!({ "since": 1 })).await;
    calls.lose_answer();
    let _ = ask(&calls, "a").await;
    let _ = ask(&calls, "a").await;

    let count = Call {
        method: "count",
        arguments: json!({ "since": 1 }),
    };
    assert_eq!(calls.all(), [find("b"), count, find("a"), find("a")]);
}

#[tokio::test]
async fn a_lost_answer_is_kept_for_the_same_call() {
    let calls = FakeCalls::default();
    calls.prepare("find", Ok("for a"));
    calls.prepare("find", Ok("for b"));
    calls.prepare("find", Ok("for c"));
    calls.lose_answer();

    assert_eq!(ask(&calls, "a").await, Err(PortError::Unavailable));
    assert_eq!(calls.all(), [find("a")], "the lost call is done");
    // Another key is another call, and only one answer gets lost.
    assert_eq!(ask(&calls, "b").await, text("for b"));
    assert_eq!(ask(&calls, "a").await, text("for a"));
    assert_eq!(ask(&calls, "a").await, text("for a"), "asked once more");
    assert_eq!(ask(&calls, "c").await, text("for c"));
}

#[tokio::test]
async fn a_lost_answer_belongs_to_its_method() {
    let calls = FakeCalls::default();
    calls.prepare("find", Ok("found"));
    calls.prepare("place", Ok("placed"));
    calls.lose_answer();

    assert_eq!(ask(&calls, "a").await, Err(PortError::Unavailable));
    let placed = calls.answer::<String>("place", json!({ "id": "a" })).await;
    assert_eq!(placed, text("placed"));
    assert_eq!(ask(&calls, "a").await, text("found"));
}

#[tokio::test]
async fn a_lost_refusal_is_kept_too() {
    let calls = FakeCalls::default();
    calls.prepare::<String>("find", Err(refused("split_open")));
    calls.lose_answer();

    assert_eq!(ask(&calls, "a").await, Err(PortError::Unavailable));
    assert_eq!(ask(&calls, "a").await, Err(refused("split_open")));
}

#[tokio::test]
async fn without_an_answer_there_is_nothing_to_keep() {
    let calls = FakeCalls::default();
    calls.lose_answer();
    assert_eq!(ask(&calls, "a").await, Err(PortError::Unavailable));
    calls.prepare("find", Ok("later"));
    assert_eq!(ask(&calls, "a").await, text("later"));
}

/// A fault of a test must not look like a module that is down.
#[tokio::test]
#[should_panic(expected = "find")]
async fn a_prepared_answer_of_another_type_stops_the_test() {
    let calls = FakeCalls::default();
    calls.prepare("find", Ok(7));
    let _ = ask(&calls, "a").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn calls_at_the_same_moment_each_get_an_answer_of_their_own() {
    const CALLS: u64 = 200;
    let calls = Arc::new(FakeCalls::default());
    for number in 0..CALLS {
        calls.prepare("count", Ok(number));
    }

    let tasks: Vec<_> = (0..CALLS)
        .map(|id| {
            let calls = calls.clone();
            tokio::spawn(async move { calls.answer::<u64>("count", json!(id)).await })
        })
        .collect();
    let mut answers = Vec::new();
    for task in tasks {
        answers.push(task.await.expect("the call does not panic"));
    }

    answers.sort_by_key(|answer| answer.clone().unwrap_or(CALLS));
    assert_eq!(answers, (0..CALLS).map(Ok).collect::<Vec<_>>());
    let mut ids: Vec<Option<u64>> = calls
        .all()
        .iter()
        .map(|call| call.arguments.as_u64())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, (0..CALLS).map(Some).collect::<Vec<_>>());
}

/// A call of a method with one argument.
async fn ask(calls: &FakeCalls, id: &str) -> Result<String, PortError> {
    calls.answer("find", json!({ "id": id })).await
}

fn find(id: &str) -> Call {
    Call {
        method: "find",
        arguments: json!({ "id": id }),
    }
}

fn text(answer: &str) -> Result<String, PortError> {
    Ok(answer.to_string())
}

fn refused(code: &str) -> PortError {
    PortError::Refused(code.to_string())
}

// Each fake. ports_a.rs of contracts checks the form of the values.

const ID: &str = "0b8f9d4e-5a52-4f0e-9c52-0f4f5f0a1b2c";
const TIME: &str = "2026-12-21T12:00:00Z";

#[tokio::test]
async fn the_fake_of_identity() {
    let fake = Arc::new(FakeIdentity::default());
    let port: Arc<dyn IdentityPort> = fake.clone();
    let mut check = Check::of(&fake.calls);
    let person = json!([{ "id": "s1", "name": "Ana", "is_active": true }]);
    let since = datetime!(2026-12-21 12:00 UTC);

    let answer = json!({ "result": "locked", "attempts_left": 0, "locked_until": TIME });
    let arguments = json!({ "staff_id": "s1", "pin": "4821" });
    check
        .call("check_pin", arguments, answer, || {
            port.check_pin("s1", "4821")
        })
        .await;
    check
        .call("list_staff", json!({}), person.clone(), || {
            port.list_staff()
        })
        .await;
    let arguments = json!({ "permission": "orders.cancel" });
    check
        .call("list_people_with", arguments, person, || {
            port.list_people_with("orders.cancel")
        })
        .await;
    let answer = json!({
        "id": "c1", "email": "ana@example.com", "display_name": "Ana", "phone": null, "locale": "gl",
    });
    let arguments = json!({ "customer_id": "c1" });
    check
        .call("profile_of", arguments, answer, || port.profile_of("c1"))
        .await;
    let arguments = json!({ "since": TIME });
    check
        .call(
            "ended_sessions",
            arguments.clone(),
            json!(["b", "a"]),
            || port.ended_sessions(since),
        )
        .await;
    check
        .call("removed_devices", arguments, json!(["d1"]), || {
            port.removed_devices(since)
        })
        .await;
    let answer = json!({ "keys": [{
        "kty": "EC", "crv": "P-256", "x": "abc", "y": "def",
        "kid": "key-1", "use": "sig", "alg": "ES256",
    }] });
    check
        .call("public_keys", json!({}), answer, || port.public_keys())
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_venue() {
    let fake = Arc::new(FakeVenue::default());
    let port: Arc<dyn VenuePort> = fake.clone();
    let mut check = Check::of(&fake.calls);

    let answer = json!({
        "read_at": TIME, "accepting_orders": true, "paused": false, "paused_until": null,
        "min_prep_minutes": 15, "last_order_before_close_min": 30, "slot_minutes": 10,
        "max_orders_per_slot": 6, "week": [], "closures": [],
    });
    check
        .call("rules", json!({}), answer, || port.rules())
        .await;
    let answer = json!({ "id": "t1", "label": "4", "zone_name": "Terraza", "is_active": true });
    let arguments = json!({ "table_id": "t1" });
    check
        .call("find_table", arguments, answer, || port.find_table("t1"))
        .await;
    let answer = json!({
        "accepting_orders": true, "online_payment_enabled": true, "paused_until": null,
        "open_now": false, "closes_at": null, "opens_at": TIME, "demo_mode": false,
        "closed_reason": "holiday",
    });
    check
        .call("public_status", json!({}), answer, || port.public_status())
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_catalog() {
    let fake = Arc::new(FakeCatalog::default());
    let port: Arc<dyn CatalogPort> = fake.clone();
    let mut check = Check::of(&fake.calls);

    let excluded = ["gluten".to_string(), "leche".to_string()];
    let arguments = json!({ "locale": "gl", "exclude_allergens": excluded });
    let answer = json!({ "categories": [], "bundles": [] });
    check
        .call("menu", arguments, answer, || {
            port.menu(Locale::Gl, &excluded)
        })
        .await;
    let answer = json!({
        "id": "d1", "name": "Pulpo", "description": null, "badge": null, "photo_url": null,
        "photo_thumb_url": null, "variants": [], "prices_cents": [1250], "is_available": true,
        "sold_out_reason": null, "allergens": [], "allergens_confirmed": true, "pairs_with": [],
        "modifier_groups": [],
    });
    let arguments = json!({ "product_id": "d1" });
    check
        .call("product", arguments, answer, || port.product("d1"))
        .await;
    let arguments = json!({
        "product_id": "d1", "locale": "en", "description": "Octopus",
        "staff_id": "s1", "staff_name": "Ana",
    });
    check
        .call("write_description", arguments, Value::Null, || {
            port.write_description("d1", Locale::En, "Octopus", "s1", "Ana")
        })
        .await;
    check
        .call("cleanup_unconfirmed_photos", json!({}), json!(3), || {
            port.cleanup_unconfirmed_photos()
        })
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_ordering() {
    let fake = Arc::new(FakeOrdering::default());
    let port: Arc<dyn OrderingPort> = fake.clone();
    let mut check = Check::of(&fake.calls);
    let actor = json!({ "staff_id": "s1", "staff_name": "Ana" });

    let answer = json!({
        "order_id": ID, "venue_id": ID, "number": "12", "status": "ready", "total_cents": 1250,
        "items": [],
    });
    check
        .call("total", json!({ "order_id": "o1" }), answer, || {
            port.total("o1")
        })
        .await;
    let arguments = json!({
        "order_id": "o1", "venue_id": "venue-1", "actor": actor, "reason": "No pulpo",
    });
    check
        .call("cancel", arguments, Value::Null, || {
            port.cancel("o1", "venue-1", value(&actor), "No pulpo")
        })
        .await;
    let arguments = json!({
        "order_id": "o1", "venue_id": "venue-1", "actor": actor, "to": "collected",
    });
    let answer = json!({ "is_applied": false, "status": "cancelled" });
    check
        .call("set_status", arguments, answer, || {
            port.set_status("o1", "venue-1", value(&actor), NextStatus::Collected)
        })
        .await;
    let order = json!({
        "channel": "glovo", "customer_name": "Ana",
        "items": [{ "variant_id": "v1", "qty": 2, "unit_price_cents": 625 }],
    });
    let arguments = json!({ "key": "k1", "order": order });
    let answer = json!({ "id": ID, "number": "12" });
    check
        .call("place_channel_order", arguments, answer, || {
            port.place_channel_order("k1", value(&order))
        })
        .await;
    let arguments = json!({ "cursor": "c1", "limit": 100 });
    let answer = json!({ "items": [], "next_cursor": "c2" });
    check
        .call("export_page", arguments, answer, || {
            port.export_page(Some("c1"), 100)
        })
        .await;
    let arguments = json!({ "after": null, "limit": 500 });
    let answer = json!({ "orders": [], "next_cursor": null });
    check
        .call("history", arguments, answer, || port.history(None, 500))
        .await;
    let answer = json!([{
        "id": "o1", "number": "12", "status": "ready", "channel": "pickup", "customer_name": null,
        "total_cents": 1250, "placed_at": TIME, "pickup_at": null, "items": [],
    }]);
    let arguments = json!({ "customer_id": "c1" });
    check
        .call("customer_orders", arguments, answer, || {
            port.customer_orders("c1")
        })
        .await;

    check.assert_no_faults();
}

#[tokio::test]
async fn the_fake_of_payments() {
    let fake = Arc::new(FakePayments::default());
    let port: Arc<dyn PaymentsPort> = fake.clone();
    let mut check = Check::of(&fake.calls);
    let actor = json!({ "staff_id": "s1", "staff_name": "Ana" });

    let comp = json!({ "kind": "percent", "percent": 50, "reason": "long_wait" });
    let arguments = json!({
        "key": "k1", "order_id": "o1", "venue_id": "venue-1", "actor": actor, "comp": comp,
    });
    let answer = json!({
        "id": ID, "order_id": ID, "kind": "percent", "amount_cents": 625, "reason": "long_wait",
        "lines": null, "given_by": "s1", "given_by_name": "Ana", "created_at": TIME,
    });
    check
        .call("comp_approved", arguments, answer, || {
            port.comp_approved("k1", "o1", "venue-1", value(&actor), value(&comp))
        })
        .await;
    let order_ids = ["o1".to_string(), "o2".to_string()];
    let arguments = json!({ "customer_id": "c1", "order_ids": order_ids });
    let answer = json!({
        "payments": [{ "id": "p1" }], "refunds": [], "split_parts": [], "saved_cards": [],
    });
    check
        .call("customer_data", arguments, answer, || {
            port.customer_data("c1", &order_ids)
        })
        .await;
    let arguments = json!({ "after": "p1", "limit": 500 });
    let answer = json!({ "payments": [], "next_cursor": null });
    check
        .call("history", arguments, answer, || {
            port.history(Some("p1"), 500)
        })
        .await;
    let arguments = json!({ "card_id": "g1", "venue_id": "venue-1", "amount_cents": 2000 });
    let answer = json!({ "redirect_url": "https://pay.example.com/s/1" });
    check
        .call("open_gift_session", arguments, answer, || {
            port.open_gift_session("g1", "venue-1", 2000)
        })
        .await;
    let arguments = json!({
        "card_id": "g1", "venue_id": "venue-1", "actor": actor, "method": "card_terminal",
        "amount_cents": 2000,
    });
    check
        .call("sell_gift_card", arguments, Value::Null, || {
            let actor = value(&actor);
            port.sell_gift_card("g1", "venue-1", actor, SaleMethod::CardTerminal, 2000)
        })
        .await;
    let arguments = json!({
        "order_id": "o1", "venue_id": "venue-1", "payment_id": "p1", "max_cents": 1250,
    });
    let answer = json!({ "payment_id": ID, "amount_cents": 1250, "left_to_pay_cents": 0 });
    check
        .call("pay_with_gift", arguments, answer, || {
            port.pay_with_gift("o1", "venue-1", "p1", 1250)
        })
        .await;

    check.assert_no_faults();
}

/// A value of a port from its JSON.
fn value<T: DeserializeOwned>(json: &Value) -> T {
    T::deserialize(json).unwrap_or_else(|error| panic!("{json} is no such value: {error}"))
}

/// Calls the methods of one fake, and collects what is wrong.
struct Check<'a> {
    calls: &'a FakeCalls,
    wanted: Vec<Call>,
    faults: Vec<String>,
}

impl<'a> Check<'a> {
    fn of(calls: &'a FakeCalls) -> Self {
        Self {
            calls,
            wanted: Vec::new(),
            faults: Vec::new(),
        }
    }

    /// Prepares an answer, calls the method and compares what came back and what was recorded.
    async fn call<'f, T: Serialize>(
        &mut self,
        method: &'static str,
        arguments: Value,
        answer: Value,
        ask: impl FnOnce() -> PortFuture<'f, T>,
    ) {
        self.calls.prepare(method, Ok(answer.clone()));
        let found = ask().await.map(|found| json!(found));
        if found != Ok(answer.clone()) {
            let fault = format!("{method}: {found:?} instead of the prepared answer {answer}");
            self.faults.push(fault);
        }

        self.wanted.push(Call { method, arguments });
        let recorded = self.calls.all();
        if recorded.last() != self.wanted.last() || recorded.len() != self.wanted.len() {
            let (found, wanted) = (recorded.last(), self.wanted.last());
            self.faults.push(format!(
                "{method}: recorded {found:?} instead of {wanted:?}"
            ));
        }
    }

    fn assert_no_faults(self) {
        assert!(!self.wanted.is_empty(), "no method was called");
        assert!(self.faults.is_empty(), "{}", self.faults.join("\n"));
    }
}
