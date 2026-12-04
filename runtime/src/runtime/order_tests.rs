use serde_json::json;

use super::*;
use crate::runtime::tests::{ANA, session};

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| (*id).to_owned()).collect()
}

fn sorted(order: &Order, user: Option<&str>, mut entries: Vec<SessionEntry>) -> Vec<String> {
    order.sort(user, &mut entries);
    entries.into_iter().map(|entry| entry.id).collect()
}

#[tokio::test]
async fn the_sessions_that_the_person_arranged_come_first_in_their_order_for_each_account() {
    let root = tempfile::tempdir().unwrap();
    let listed = || {
        ["a", "b", "c", "d"]
            .map(|id| session(id, json!({})))
            .to_vec()
    };
    let mut order = Order::load(root.path());
    order.arrange(ANA, &ids(&["c", "a"]), &listed());
    assert_eq!(sorted(&order, ANA, listed()), ["c", "a", "b", "d"]);
    assert_eq!(sorted(&order, Some("ben"), listed()), ["a", "b", "c", "d"]);
    order.saved().await;
    let restarted = Order::load(root.path());
    assert_eq!(sorted(&restarted, ANA, listed()), ["c", "a", "b", "d"]);
}

#[tokio::test]
async fn the_saved_order_stays_small_enough_to_load_after_a_restart() {
    let root = tempfile::tempdir().unwrap();
    let mut order = Order::load(root.path());
    let deep = "\"".repeat(4090);
    let listed = (0..MOST_PLACES)
        .map(|number| {
            session(
                &number.to_string(),
                json!({"workingDir": format!("/{number}{deep}")}),
            )
        })
        .collect::<Vec<_>>();
    for entry in &listed {
        order.arrange(ANA, std::slice::from_ref(&entry.id), &listed);
    }
    order.saved().await;
    let places = &Order::load(root.path()).accounts["ana"];
    assert!(places.len() < MOST_PLACES);
    assert_eq!(
        places.last().map(|place| place.id.as_str()),
        Some((MOST_PLACES - 1).to_string().as_str())
    );
}
