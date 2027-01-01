//! The part that all fakes share.

use std::sync::Arc;

use contracts::ports::PortError;
use serde_json::json;
use testkit::fakes::{Call, FakeCalls};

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
