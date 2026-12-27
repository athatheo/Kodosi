use serde_json::json;

use super::*;
use crate::network::fake_backend::Script;

fn answer(text: &str) -> Url {
    Url::parse(text).unwrap()
}

fn token() -> serde_json::Value {
    json!({"access_token":"access","refresh_token":"refresh","expires_in":60,"token_type":"Bearer"})
}

async fn issuer(replies: impl IntoIterator<Item = serde_json::Value>) -> (Script, Oidc) {
    let server = Script::start().await;
    let address = &server.address;
    let discovery = json!({
        "issuer": address,
        "authorization_endpoint": format!("{address}/auth"),
        "token_endpoint": format!("{address}/token"),
        "device_authorization_endpoint": format!("{address}/device"),
    });
    server.answers(
        std::iter::once(discovery)
            .chain(replies)
            .map(|reply| (200, reply)),
    );
    let scopes = ["openid".to_owned()];
    let oidc = Oidc::new(|| Ok(Client::new()), address, "kodosi-app".into(), &scopes).unwrap();
    (server, oidc)
}

fn forms(server: &Script) -> Vec<Url> {
    let asked = server.asked();
    let posted = asked.iter().filter_map(|line| line.strip_prefix("POST "));
    posted
        .map(|line| answer(&format!("http://form/?{}", line.split_once(' ').unwrap().1)))
        .collect()
}

fn query(url: &Url, name: &str) -> String {
    url.query_pairs()
        .find(|(key, _)| key == name)
        .unwrap()
        .1
        .into_owned()
}

#[tokio::test]
async fn a_browser_sign_in_proves_its_challenge_when_it_trades_the_code() {
    let (server, oidc) = issuer([token()]).await;
    let login = oidc
        .browser(
            "http://127.0.0.1:9/callback",
            crate::text::Language::Chinese,
        )
        .await
        .unwrap();
    let page = answer(&login.page);
    assert_eq!(page.path(), "/auth");
    assert_eq!(query(&page, "client_id"), "kodosi-app");
    assert_eq!(query(&page, "ui_locales"), "zh-CN");
    assert_eq!(query(&page, "response_type"), "code");
    assert_eq!(query(&page, "redirect_uri"), "http://127.0.0.1:9/callback");
    assert_eq!(query(&page, "code_challenge_method"), "S256");
    assert_eq!(
        query(&page, "prompt"),
        "login",
        "a sign-in after a sign-out asks for the account, though the browser is still signed in"
    );
    let reply = answer(&format!(
        "http://127.0.0.1:9/callback?state={}&code=the-code&iss={}",
        query(&page, "state"),
        server.address
    ));
    let tokens = oidc.redeem(&login, &reply).await.unwrap();
    assert_eq!(*tokens.access_token, "access");
    let form = &forms(&server)[0];
    assert_eq!(query(form, "grant_type"), "authorization_code");
    assert_eq!(query(form, "code"), "the-code");
    assert_eq!(query(form, "redirect_uri"), "http://127.0.0.1:9/callback");
    assert_eq!(
        challenge(&query(form, "code_verifier")),
        query(&page, "code_challenge")
    );
}

#[tokio::test]
async fn a_device_sign_in_proves_its_challenge_when_it_asks_for_tokens() {
    let device = json!({
        "device_code": "device", "user_code": "ABCD-EFGH", "expires_in": 60, "interval": 1,
        "verification_uri": "http://127.0.0.1:9/device",
    });
    let (server, oidc) = issuer([device, token()]).await;
    let login = oidc.start().await.unwrap();
    let tokens = oidc.poll(login).await.unwrap();
    assert_eq!(*tokens.access_token, "access");
    let forms = forms(&server);
    assert_eq!(query(&forms[0], "code_challenge_method"), "S256");
    assert_eq!(
        challenge(&query(&forms[1], "code_verifier")),
        query(&forms[0], "code_challenge")
    );
}

#[test]
fn refresh_retains_previous_refresh_token_when_server_omits_it() {
    let reply = br#"{"access_token":"new-access","expires_in":60,"token_type":"Bearer"}"#;
    let retained = "retained-refresh".to_owned().into();
    let refreshed = tokens(reply, Some(&retained)).unwrap();
    assert_eq!(*refreshed.access_token, "new-access");
    assert_eq!(refreshed.refresh_token, Some(retained));
    assert!(refreshed.expires_at > crate::clock::now_ms());
}

#[test]
fn only_a_rejected_grant_ends_the_sign_in() {
    let ends = |reply: &[u8]| error_in(reply) == "invalid_grant";
    assert!(ends(
        br#"{"error":"invalid_grant","error_description":"Token is not active"}"#
    ));
    assert!(!ends(br#"{"error":"invalid_client"}"#));
    assert!(!ends(b"<html>Bad Gateway</html>"));
}
