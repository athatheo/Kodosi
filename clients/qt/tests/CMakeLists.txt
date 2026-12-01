function(kodosi_test name source)
    qt_add_executable(${name} ${source})
    target_link_libraries(${name} PRIVATE
        kodosi-application kodosi-desktop-integration kodosi-terminal-kernel
        kodosi-ghostty-vt Qt6::Test Qt6::Widgets Qt6::QuickControls2)
    set_target_properties(${name} PROPERTIES TEST_LAUNCHER "${KODOSI_TEST_LAUNCHER}")
    add_test(NAME ${name} COMMAND ${name})
    set_tests_properties(${name} PROPERTIES
        ENVIRONMENT "${KODOSI_TEST_ENVIRONMENT}"
        ENVIRONMENT_MODIFICATION "${KODOSI_TEST_ENVIRONMENT_MODIFICATION}"
        TIMEOUT 60)
endfunction()

qt_add_executable(kodosi-runtime-tests tst_runtime_bridge.cpp RuntimeApiFixture.cpp)
target_link_libraries(kodosi-runtime-tests PRIVATE kodosi-runtime Kodosi::RustRuntime Qt6::Test)
add_test(NAME kodosi-runtime-tests COMMAND kodosi-runtime-tests)
set_tests_properties(kodosi-runtime-tests PROPERTIES
    ENVIRONMENT_MODIFICATION "${KODOSI_TEST_ENVIRONMENT_MODIFICATION}")

kodosi_test(kodosi-workspace-tests tst_workspace.cpp)
kodosi_test(kodosi-canvas-model-tests tst_canvas_model.cpp)
target_link_libraries(kodosi-canvas-model-tests PRIVATE kodosi-canvas-web)
set(KODOSI_PICTURE_FIXTURES "${CMAKE_CURRENT_SOURCE_DIR}/../../../runtime/src/terminal/fixtures")
kodosi_test(kodosi-terminal-chat-tests tst_terminal_chat.cpp)
target_link_libraries(kodosi-terminal-chat-tests PRIVATE Kodosi::RustRuntime)
target_compile_definitions(kodosi-terminal-chat-tests PRIVATE KODOSI_PICTURE_FIXTURES="${KODOSI_PICTURE_FIXTURES}")
kodosi_test(kodosi-provider-models-tests tst_provider_models.cpp)
kodosi_test(kodosi-desktop-file-integration-tests tst_desktop_file_integration.cpp)
kodosi_test(kodosi-app-activation-tests tst_app_activation.cpp)
kodosi_test(kodosi-application-lifecycle-model-tests tst_application_lifecycle_model.cpp)
kodosi_test(kodosi-terminal-kernel-tests tst_terminal_kernel.cpp)
target_compile_definitions(kodosi-terminal-kernel-tests PRIVATE KODOSI_PICTURE_FIXTURES="${KODOSI_PICTURE_FIXTURES}")
kodosi_test(kodosi-terminal-notifications-tests tst_terminal_notifications.cpp)
kodosi_test(kodosi-presence-tests tst_presence.cpp)
kodosi_test(kodosi-terminal-type-ahead-tests tst_terminal_type_ahead.cpp)
if(LINUX)
    kodosi_test(kodosi-freedesktop-notification-driver-tests tst_freedesktop_notification_driver.cpp)
endif()
if(WIN32)
    kodosi_test(kodosi-package-update-tests tst_package_update.cpp)
endif()

kodosi_test(kodosi-control-tests tst_controls.cpp)
target_link_libraries(kodosi-control-tests PRIVATE kodosi-uiplugin)
kodosi_test(kodosi-light-track-tests tst_light_track.cpp)
target_link_libraries(kodosi-light-track-tests PRIVATE kodosi-uiplugin)
