use futures_util::FutureExt as _;

use super::*;

#[tokio::test]
async fn a_start_takes_the_agents_that_the_host_knows_and_never_waits_for_the_shell_to_list_them_again()
 {
    let root = tempfile::tempdir().unwrap();
    let launcher = Arc::new(Launcher::load(
        root.path(),
        root.path(),
        &root.path().join("zsh"),
    ));
    let known = AgentCatalog {
        agents: Vec::new(),
        kodosi: Some("kodosi".to_owned()),
        choice: AgentChoice::default(),
    };
    let long_ago = Instant::now().checked_sub(CATALOG_LIFE * 2).unwrap();
    launcher.state().catalog = Some((long_ago, known.clone()));

    let listed = launcher
        .known_catalog(false)
        .now_or_never()
        .expect("a start waited for the person's shell");
    assert_eq!(listed, Ok(known));
}
