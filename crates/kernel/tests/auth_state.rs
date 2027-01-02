//! The list of ended sessions. The two cases are those of `session-denylist.test.ts`.

use std::sync::Arc;
use std::time::Duration;

use kernel::auth::session_denylist::{self, RevokedSessions, SessionDenylist};
use kernel::error::ErrorCode;
use tokio::time::advance;

#[tokio::test(start_paused = true)]
async fn session_denylist_remembers_each_revoked_session_for_an_hour() {
    let list = SessionDenylist::new();
    list.fill(&ids(&["old"]));
    list.revoke(&ids(&["a", "b"]));
    assert_eq!(
        revoked(&list, &["old", "a", "b", "c", "A", ""]),
        ["old", "a", "b"]
    );

    // The second time counts from its own moment.
    advance(Duration::from_secs(3000)).await;
    list.revoke(&ids(&["b"]));
    advance(Duration::from_secs(599)).await;
    assert_eq!(revoked(&list, &["old", "a", "b"]), ["old", "a", "b"]);
    advance(Duration::from_secs(2)).await;
    assert_eq!(revoked(&list, &["old", "a", "b"]), ["b"]);

    // Old ids leave the memory, at the latest with the next one.
    list.revoke(&ids(&["d"]));
    assert_eq!(list.kept(), 2, "b and d");
}

#[tokio::test(start_paused = true)]
async fn session_denylist_adds_nothing_for_no_sessions_and_passes_on_a_store_failure() {
    let list = SessionDenylist::new();
    list.revoke(&ids(&["early"]));
    for id in ["early", "a"] {
        let error = list.is_revoked(id).expect_err("nobody has filled the list");
        assert_eq!(error.code, ErrorCode::Internal);
    }

    list.fill(&[]);
    assert_eq!(revoked(&list, &["early", "a"]), ["early"]);
    list.revoke(&[]);
    assert_eq!(list.kept(), 1, "early");

    // The list of the server behaves the same. `Auth` takes it as it is, and sees what comes in later.
    // Only this test uses it: it belongs to the whole process.
    let for_auth: Arc<dyn RevokedSessions> = session_denylist::list();
    session_denylist::revoke(&ids(&["s1"]));
    assert!(session_denylist::is_revoked("s1").is_err());
    session_denylist::fill(&ids(&["s0"]));
    let answers = ["s0", "s1", "s2"].map(|id| session_denylist::is_revoked(id).ok());
    assert_eq!(answers, [Some(true), Some(true), Some(false)]);
    let seen_by_auth = for_auth.is_revoked("s1");
    assert!(seen_by_auth.expect("it is filled"), "one list for all");
}

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(ToString::to_string).collect()
}

/// Those of `asked` that the list refuses.
fn revoked<'a>(list: &SessionDenylist, asked: &[&'a str]) -> Vec<&'a str> {
    let mut found = asked.to_vec();
    found.retain(|id| list.is_revoked(id).expect("the list is filled"));
    found
}
