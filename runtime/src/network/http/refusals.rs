//! The words for what the server refuses.

use serde_json::Value;

use crate::text::Text;

/// What a person reads when the server refused.
pub(crate) fn message(status: u16, body: &Value) -> Text {
    let words = body["error"].as_str().unwrap_or_default();
    let known = || refusals().into_iter().find(|text| text.words() == words);
    if let Some(text) = plan_limit(body).or_else(known) {
        return text;
    }
    match status {
        404 => text!("That no longer exists on the Kodosi server."),
        409 => {
            tracing::info!(words, "the server has something newer");
            text!("This changed somewhere else at the same time. Try again.")
        }
        429 => text!("Too many requests. Wait a minute and try again."),
        500..=599 => text!("The Kodosi server had a problem. Try again in a moment."),
        _ if words.is_empty() => text!("The Kodosi server could not complete the request."),
        _ => Text::plain(words.chars().take(512).collect::<String>()),
    }
}

fn plan_limit(body: &Value) -> Option<Text> {
    let most = body["most"].as_u64()?;
    Some(match body["limit"].as_str()? {
        "projects" => text!(
            "You own the most projects that you can own ({most}). Delete a project to make a new one.",
            most = most
        ),
        "projectPeople" => text!(
            "This project has the most people that it can have ({most}), with its open invitations.",
            most = most
        ),
        "sharePeople" => text!(
            "You chose more people than a session can have ({most}).",
            most = most
        ),
        "friends" => text!(
            "You have the most friends that you can have ({most}). Remove a friend first.",
            most = most
        ),
        "friendRequests" => text!(
            "You have the most open friend requests that you can have ({most}). Wait for an answer, or cancel a request.",
            most = most
        ),
        "devices" => text!(
            "This account has the most devices that it can have ({most}). Remove a device in Settings on one of your devices, then try again.",
            most = most
        ),
        "devicesRecovering" => text!(
            "This account has the most devices that it can have ({most}). Remove a device in Settings on one of your devices, then try again. If you have no other device, start fresh on this device.",
            most = most
        ),
        _ => return None,
    })
}

/// Every sentence with which the server refuses something that a person can ask for. What it says about a state that
/// changed has one sentence for all, in `message`.
fn refusals() -> Vec<Text> {
    vec![
        text!("An existing trusted device must approve this device."),
        text!("Another Kodosi account has this user name."),
        text!("Approve this device before you use shared sessions."),
        text!("Choose another person."),
        text!("Delete your account on the account page of the sign-in service."),
        text!("Invite an accepted friend."),
        text!("Leave a project before you join or make another."),
        text!("Leave the project to leave its shared sessions."),
        text!("No Kodosi account has this user name."),
        text!("Only the computer that hosts a session can add it."),
        text!("Only the computer that hosts this session can change it."),
        text!("Only the owner can change this session."),
        text!("Remove the current recovery key first."),
        text!("Share a session only with accepted friends."),
        text!("Sign in again to delete your account."),
        text!("Sign in again to start fresh on this device."),
        text!("That computer is busy. Try again in a moment."),
        text!("That computer is not online."),
        text!("The Kodosi server is busy. Open the session again in a moment."),
        text!("The connection is too slow."),
        text!("The device challenge expired or was already used."),
        text!("The device connection closed."),
        text!("The device proof is expired or dated in the future."),
        text!("The session's computer is offline."),
        text!("The owner cannot leave the project. Delete it instead."),
        text!("The project has reached its item limit."),
        text!("The server could not check this session; try again."),
        text!("The server has reached its limit of session connections."),
        text!("The sign-in service gave no user name that Kodosi can use."),
        text!("There are too many sessions to list."),
        text!("You have too many reports waiting for review. Try again later."),
        text!("This Kodosi account was deleted."),
        text!("This account has no recovery key."),
        text!("This device was removed."),
        text!("This invitation is no longer available."),
        text!("This operation is not authorized."),
        text!("This person does not take friend requests from you."),
        text!("This person has the most friends that they can have."),
        text!("This person has too many open friend requests. Try again later."),
        text!("This person has too many open project invitations."),
        text!(
            "This project is full, because its tasks and repositories use all of its space. Make a new project to continue."
        ),
        text!("This session is no longer available."),
        text!("This session is not shared with you."),
        text!(
            "This session is shared with its project. Remove it from the project to share it with friends."
        ),
        text!("This session was replaced."),
        text!("Too many connected participants."),
        text!("Too many device connections."),
        text!(
            "Too many of your sessions wait to close on offline computers. Remove the computers that do not come back."
        ),
        text!("Too many open views."),
        text!("Too many pending device approvals."),
        text!("Unblock this person first."),
        text!("You can delete only your own messages."),
        text!("You cannot leave your own session."),
        text!("You have too many sessions."),
        text!("You tried too many user names. You can try another one in 30 minutes."),
    ]
}
