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
async fn a_list_that_the_person_arranges_again_moves_to_the_end_and_the_oldest_places_go() {
    let root = tempfile::tempdir().unwrap();
    let mut order = Order::load(root.path());
    let lists = (0..=MOST_PLACES / 2)
        .map(|list| {
            ["a", "b"]
                .map(|id| {
                    session(
                        &format!("{list}{id}"),
                        json!({"workingDir": format!("/{list}")}),
                    )
                })
                .to_vec()
        })
        .collect::<Vec<_>>();
    let listed = lists.concat();
    for list in &lists {
        let arranged = list
            .iter()
            .map(|entry| entry.id.clone())
            .collect::<Vec<_>>();
        order.arrange(ANA, &arranged, &listed);
    }
    order.arrange(ANA, &ids(&["1b", "1a"]), &listed);
    let places = order.accounts["ana"]
        .iter()
        .map(|place| place.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(places.len(), MOST_PLACES);
    assert_eq!(places[..2], ["2a", "2b"]);
    assert_eq!(places[MOST_PLACES - 2..], ["1b", "1a"]);
}

#[tokio::test]
async fn a_place_follows_its_session_to_the_restart_on_the_same_computer_of_the_same_owner() {
    let root = tempfile::tempdir().unwrap();
    let mut order = Order::load(root.path());
    let (old, other) = (session("old", json!({})), session("other", json!({})));
    order.arrange(ANA, &ids(&["old", "other"]), &[old.clone(), other.clone()]);
    let restart = session("new", json!({"restoredFrom": "old"}));
    for stranger in [
        session("new", json!({"restoredFrom": "old", "ownerUserId": "ben"})),
        session(
            "new",
            json!({"restoredFrom": "old", "hostDeviceId": "laptop"}),
        ),
    ] {
        assert!(!order.follow(ANA, &[stranger, other.clone()]));
    }
    order.follow(ANA, &[old, other.clone(), restart.clone()]);
    let stranger = session("zzz", json!({"restoredFrom": "old", "ownerUserId": "ben"}));
    order.follow(ANA, &[other.clone(), restart.clone(), stranger]);
    assert_eq!(sorted(&order, ANA, vec![other, restart]), ["new", "other"]);
}

#[tokio::test]
async fn a_place_follows_a_session_that_this_device_restored_before_the_service_names_its_computer()
{
    let root = tempfile::tempdir().unwrap();
    let mut order = Order::load(root.path());
    let other = session("other", json!({"kind": "local"}));
    order.arrange(
        ANA,
        &ids(&["old", "other"]),
        &[session("old", json!({"kind": "local"})), other.clone()],
    );
    let restored = session(
        "new",
        json!({"kind": "local", "restoredFrom": "old", "hostDeviceId": null}),
    );
    let listed = vec![other, restored];
    order.follow(ANA, &listed);
    assert_eq!(sorted(&order, ANA, listed), ["new", "other"]);
}

#[tokio::test]
async fn a_session_that_moves_to_another_folder_comes_last_there_and_has_its_place_back_home() {
    let root = tempfile::tempdir().unwrap();
    let mut order = Order::load(root.path());
    let at = |id: &str, folder: &str| session(id, json!({"workingDir": folder}));
    order.arrange(
        ANA,
        &ids(&["d", "c"]),
        &[at("c", "/other"), at("d", "/other")],
    );
    order.arrange(
        ANA,
        &ids(&["b", "a"]),
        &[
            at("a", "/repo"),
            at("b", "/repo"),
            at("c", "/other"),
            at("d", "/other"),
        ],
    );
    let moved = vec![at("a", "/repo"), at("b", "/repo"), at("d", "/repo")];
    assert_eq!(sorted(&order, ANA, moved), ["b", "a", "d"]);
    let back = vec![at("c", "/other"), at("d", "/other")];
    assert_eq!(sorted(&order, ANA, back), ["d", "c"]);
}

#[tokio::test]
async fn a_session_that_the_person_left_out_of_its_list_comes_back_last() {
    let root = tempfile::tempdir().unwrap();
    let mut order = Order::load(root.path());
    let listed = || ["a", "b", "c"].map(|id| session(id, json!({}))).to_vec();
    order.arrange(ANA, &ids(&["c", "a", "b"]), &listed());
    order.arrange(ANA, &ids(&["b", "c"]), &listed());
    assert_eq!(sorted(&order, ANA, listed()), ["b", "c", "a"]);
}

#[tokio::test]
async fn when_there_are_too_many_places_those_of_sessions_that_are_gone_go_first() {
    let root = tempfile::tempdir().unwrap();
    let mut order = Order::load(root.path());
    let at = |id: String, folder: &str| session(&id, json!({"workingDir": folder}));
    let live = ["a1", "a2", "a3"]
        .map(|id| at(id.to_owned(), "/a"))
        .to_vec();
    order.arrange(ANA, &ids(&["a3", "a1", "a2"]), &live);
    let closed = (0..MOST_PLACES - live.len())
        .map(|place| at(format!("closed{place}"), "/closed"))
        .collect::<Vec<_>>();
    let arranged = closed
        .iter()
        .map(|entry| entry.id.clone())
        .collect::<Vec<_>>();
    order.arrange(ANA, &arranged, &[live.clone(), closed].concat());
    let new = ["n1", "n2"].map(|id| at(id.to_owned(), "/n")).to_vec();
    order.arrange(ANA, &ids(&["n2", "n1"]), &[live.clone(), new].concat());
    assert_eq!(order.accounts["ana"].len(), MOST_PLACES);
    assert_eq!(sorted(&order, ANA, live), ["a3", "a1", "a2"]);
}

#[tokio::test]
async fn arranging_a_list_leaves_the_sessions_of_other_lists_in_their_places() {
    let root = tempfile::tempdir().unwrap();
    let mut order = Order::load(root.path());
    let at = |id: &str, folder: &str| session(id, json!({"workingDir": folder}));
    let listed = || {
        vec![
            at("a1", "/a"),
            at("b1", "/b"),
            at("a2", "/a"),
            at("b2", "/b"),
        ]
    };
    order.arrange(ANA, &ids(&["a2", "a1"]), &listed());
    assert_eq!(sorted(&order, ANA, listed()), ["a2", "b1", "a1", "b2"]);
}

#[tokio::test]
async fn the_sessions_of_this_computer_keep_their_list_when_the_service_names_their_computer() {
    let root = tempfile::tempdir().unwrap();
    let mut order = Order::load(root.path());
    let here = |id: &str, host: Option<&str>| {
        session(
            id,
            json!({"kind": "local", "workingDir": "/repo", "hostDeviceId": host}),
        )
    };
    let unnamed = ["h", "b", "a"].map(|id| here(id, None)).to_vec();
    order.arrange(ANA, &ids(&["h", "b", "a"]), &unnamed);
    let named = ["h", "b", "a"].map(|id| here(id, Some("studio"))).to_vec();
    order.arrange(ANA, &ids(&["a", "b"]), &named);
    assert_eq!(sorted(&order, ANA, named), ["a", "b", "h"]);
}

#[tokio::test]
async fn a_session_that_went_to_another_folder_before_a_drop_leaves_the_order_there_alone() {
    let root = tempfile::tempdir().unwrap();
    let mut order = Order::load(root.path());
    let at = |id: &str, folder: &str| session(id, json!({"workingDir": folder}));
    order.arrange(
        ANA,
        &ids(&["y", "x"]),
        &[at("x", "/other"), at("y", "/other")],
    );
    let listed = vec![
        at("a", "/repo"),
        at("b", "/repo"),
        at("c", "/other"),
        at("x", "/other"),
        at("y", "/other"),
    ];
    order.arrange(ANA, &ids(&["c", "b", "a"]), &listed);
    assert_eq!(sorted(&order, ANA, listed), ["b", "a", "y", "x", "c"]);
}

#[tokio::test]
async fn a_drop_whose_sessions_are_now_in_two_lists_arranges_the_list_that_they_cover() {
    let root = tempfile::tempdir().unwrap();
    let mut order = Order::load(root.path());
    let at = |id: &str, folder: &str| session(id, json!({"workingDir": folder}));
    order.arrange(
        ANA,
        &ids(&["w2", "w1"]),
        &[at("w1", "/web"), at("w2", "/web")],
    );
    let listed = vec![
        at("w1", "/web"),
        at("w2", "/web"),
        at("x", "/api"),
        at("y", "/web"),
    ];
    order.arrange(ANA, &ids(&["y", "x"]), &listed);
    assert_eq!(sorted(&order, ANA, listed), ["w2", "w1", "x", "y"]);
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
