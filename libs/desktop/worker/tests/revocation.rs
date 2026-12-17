#[cfg(target_os = "macos")]
#[test]
fn stopping_the_worker_refuses_even_a_pending_script_without_a_target() {
    cua_driver_core::revoke_input();
    let result = platform_macos::apple_events::run_script(
        "return 1",
        &[],
        std::time::Duration::from_secs(2),
    );
    assert!(matches!(result, Err(error) if error.code == "revoked"));
}
