# A folder is the list of its files. A new file needs no line here.
function(kodosi_files variable)
    file(GLOB files RELATIVE "${CMAKE_CURRENT_SOURCE_DIR}" CONFIGURE_DEPENDS ${ARGN})
    set(${variable} ${files} PARENT_SCOPE)
endfunction()

set_source_files_properties(
    qml/Theme/KodosiTheme.qml
    qml/Theme/Identity.qml
    qml/Dosi/Fold.qml
    qml/Shell/Ask.qml
    qml/Controls/Place.qml
    qml/Controls/Tip.qml
    qml/Composer/Mentions.qml
    qml/Prose/Prose.qml
    qml/Signs/KIconPaths.qml
    qml/Launcher/AgentOptions.qml
    qml/Canvas/DocumentViews.qml
    qml/Canvas/FileKinds.qml
    PROPERTIES QT_QML_SINGLETON_TYPE TRUE
)
kodosi_files(pages qml/Settings/*Settings.qml qml/Settings/AgentDefaults.qml qml/Settings/SectionBar.qml)
set_source_files_properties(${pages} PROPERTIES QT_QML_INTERNAL_TYPE TRUE)

kodosi_files(files runtime/*.[ch]pp)
qt_add_library(kodosi-runtime STATIC ${files})

target_include_directories(kodosi-runtime
    PUBLIC
        "${CMAKE_CURRENT_SOURCE_DIR}"
)

target_link_libraries(kodosi-runtime
    PUBLIC
        Qt6::Core
    PRIVATE
        Kodosi::RustRuntime
)

kodosi_files(files app/App*.[ch]pp logging/*.[ch]pp presentation/*.[ch]pp presentation/*/*.[ch]pp)
list(FILTER files EXCLUDE REGEX "AppDependencies")
qt_add_library(kodosi-application STATIC ${files})

target_include_directories(kodosi-application
    PUBLIC
        "${CMAKE_CURRENT_SOURCE_DIR}"
)

target_link_libraries(kodosi-application
    PUBLIC
        Qt6::Core
        kodosi-runtime
    PRIVATE
        Kodosi::RustRuntime
        Qt6::Gui
        Qt6::GuiPrivate
        Qt6::Quick
)

kodosi_files(files platform/*.[ch]pp platform/${KODOSI_PLATFORM}/*.[ch]pp)
qt_add_library(kodosi-desktop-integration STATIC ${files})

target_include_directories(kodosi-desktop-integration
    PUBLIC
        "${CMAKE_CURRENT_SOURCE_DIR}"
)

target_link_libraries(kodosi-desktop-integration
    PUBLIC
        Qt6::Core
        ${KODOSI_PLATFORM_LIBRARIES}
        kodosi-application
    PRIVATE
        Qt6::Gui
        Qt6::Widgets
)

if(LINUX)
    qt_generate_wayland_protocol_client_sources(kodosi-desktop-integration
        FILES "${CMAKE_CURRENT_SOURCE_DIR}/platform/linux/ext-idle-notify-v1.xml"
    )
endif()
if(WIN32)
    target_link_libraries(kodosi-desktop-integration PRIVATE Qt6::GuiPrivate)
endif()

qt_add_resources(kodosi-desktop-integration "tray"
    PREFIX "/kodosi"
    BASE platform
    FILES platform/kodosi-tray.svg
)

kodosi_files(files scene/*.[ch]pp)
qt_add_library(kodosi-scene STATIC ${files})
target_include_directories(kodosi-scene PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}")
target_link_libraries(kodosi-scene PUBLIC Qt6::Quick PRIVATE Qt6::GuiPrivate)

kodosi_files(files accessibility/*.[ch]pp terminal/*.[ch]pp)
# Android builds the same file as C.
set(shared_terminal "${PROJECT_SOURCE_DIR}/../terminal")
set_source_files_properties("${shared_terminal}/kodosi_vt.c" PROPERTIES LANGUAGE CXX)
qt_add_library(kodosi-terminal-kernel STATIC ${files} "${shared_terminal}/kodosi_vt.c")

kodosi_files(files canvas/*.[ch]pp)
list(FILTER files EXCLUDE REGEX "VideoGpu")
qt_add_library(kodosi-canvas-web STATIC ${files})

target_include_directories(kodosi-canvas-web
    PUBLIC
        "${CMAKE_CURRENT_SOURCE_DIR}"
)

target_link_libraries(kodosi-canvas-web
    PUBLIC
        Qt6::Quick
        Qt6::WebEngineQuick
        kodosi-application
    PRIVATE
        Qt6::WebEngineCore
        Kodosi::RustRuntime
        kodosi-scene
)

qt_add_shaders(kodosi-canvas-web "kodosi-video-shaders"
    BATCHABLE
    PREFIX "/kodosi/shaders"
    BASE canvas/shaders
    FILES
        canvas/shaders/video.vert
        canvas/shaders/video.frag
)
target_link_libraries(kodosi-canvas-web PRIVATE Qt6::GuiPrivate Qt6::Multimedia FFmpeg::avcodec FFmpeg::avutil)
if(WIN32)
    target_sources(kodosi-canvas-web PRIVATE canvas/VideoGpuWindows.cpp)
    target_link_libraries(kodosi-canvas-web PRIVATE d3d11 dxgi dxguid)
else()
    find_package(OpenGL REQUIRED COMPONENTS EGL)
    target_sources(kodosi-canvas-web PRIVATE canvas/VideoGpuLinux.cpp)
    target_link_libraries(kodosi-canvas-web PRIVATE OpenGL::EGL FFmpeg::va)
endif()

qt_add_library(kodosi-qml-models STATIC)
qt_add_qml_module(kodosi-qml-models
    URI Kodosi.Models
    VERSION 1.0
    OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/Kodosi/Models"
    DEPENDENCIES
        QtQuick
        QtWebEngine
    SOURCES
        app/QmlModelTypes.hpp
)

target_include_directories(kodosi-qml-models
    PRIVATE
        "${CMAKE_CURRENT_SOURCE_DIR}/app"
)

target_link_libraries(kodosi-qml-models
    PUBLIC
        Qt6::Qml
        kodosi-desktop-integration
        kodosi-application
        kodosi-canvas-web
        kodosi-terminal-kernel
)

target_include_directories(kodosi-terminal-kernel PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}" PRIVATE "${shared_terminal}")

target_link_libraries(kodosi-terminal-kernel
    PUBLIC
        Qt6::Core
        Qt6::Gui
        Qt6::Quick
        kodosi-application
    PRIVATE
        Qt6::QuickPrivate
        Kodosi::RustRuntime
        kodosi-ghostty-vt
        kodosi-scene
)

qt_add_executable(kodosi-qt
    app/main.cpp
    app/AppDependencies.cpp
)

kodosi_files(controls controls/*.[ch]pp)
kodosi_files(views qml/*.qml qml/*/*.qml qml/*/*/*.qml)
qt_add_library(kodosi-ui STATIC)
if(NOT CMAKE_BUILD_TYPE STREQUAL "Release")
    set_target_properties(kodosi-ui PROPERTIES QT_QMLCACHEGEN_ARGUMENTS "--only-bytecode")
endif()
qt_add_qml_module(kodosi-ui
    URI Kodosi
    OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/Kodosi"
    VERSION 1.0
    DEPENDENCIES
        Kodosi.Models
        QtWebChannel
    SOURCES ${controls}
    QML_FILES ${views}
    RESOURCES
        qml/assets/kodosi-mark.png
        qml/assets/kodosi-wordmark.png
        qml/assets/providers/antigravity-dark.svg
        qml/assets/providers/claude-mark.svg
        qml/assets/providers/copilot-dark.svg
        qml/assets/providers/codex-dark.svg
        qml/assets/providers/cursor-dark.svg
        qml/assets/providers/opencode-dark.svg
)

target_link_libraries(kodosi-ui PUBLIC Qt6::Quick Qt6::QuickControls2 Qt6::WebEngineQuick kodosi-qml-modelsplugin
    PRIVATE Qt6::GuiPrivate)
target_include_directories(kodosi-ui PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/controls")
set_source_files_properties(${controls}
    PROPERTIES COMPILE_OPTIONS "${KODOSI_COMPILE_OPTIONS}")

target_link_libraries(kodosi-qt
    PRIVATE
        Kodosi::RustRuntime
        Qt6::Core
        Qt6::Gui
        Qt6::Network
        Qt6::Qml
        Qt6::Quick
        Qt6::WebChannelQuick
        Qt6::Widgets
        kodosi-desktop-integration
        kodosi-application
        kodosi-terminal-kernel
        kodosi-canvas-web
        kodosi-qml-modelsplugin
        kodosi-uiplugin
)

set(KODOSI_LANGUAGES de el es fr it ja ko zh_CN)
list(TRANSFORM KODOSI_LANGUAGES REPLACE "^(.+)$" "${CMAKE_CURRENT_SOURCE_DIR}/../i18n/kodosi_\\1.ts"
    OUTPUT_VARIABLE KODOSI_TS_FILES)
set(KODOSI_PLURALS_TS_FILE "${CMAKE_CURRENT_SOURCE_DIR}/../i18n/kodosi_en.ts")
qt_add_lupdate(
    TS_FILES ${KODOSI_TS_FILES}
    PLURALS_TS_FILE "${KODOSI_PLURALS_TS_FILE}"
    SOURCE_TARGETS kodosi-qt kodosi-ui kodosi-application kodosi-qml-models kodosi-desktop-integration
        kodosi-canvas-web kodosi-terminal-kernel kodosi-runtime
    LUPDATE_TARGET kodosi-translations-update
    OPTIONS -no-obsolete -locations none
    NO_GLOBAL_TARGET
)
set(KODOSI_TS_CHECK_DIR "${CMAKE_CURRENT_BINARY_DIR}/translations-check")
list(TRANSFORM KODOSI_LANGUAGES REPLACE "^(.+)$" "${KODOSI_TS_CHECK_DIR}/kodosi_\\1.ts"
    OUTPUT_VARIABLE KODOSI_TS_CHECK_FILES)
add_custom_target(kodosi-translations-check-copy
    COMMAND "${CMAKE_COMMAND}" -E rm -rf "${KODOSI_TS_CHECK_DIR}"
    COMMAND "${CMAKE_COMMAND}" -E make_directory "${KODOSI_TS_CHECK_DIR}"
    COMMAND "${CMAKE_COMMAND}" -E copy ${KODOSI_TS_FILES} "${KODOSI_PLURALS_TS_FILE}" "${KODOSI_TS_CHECK_DIR}"
)
qt_add_lupdate(
    TS_FILES ${KODOSI_TS_CHECK_FILES}
    PLURALS_TS_FILE "${KODOSI_TS_CHECK_DIR}/kodosi_en.ts"
    SOURCE_TARGETS kodosi-qt kodosi-ui kodosi-application kodosi-qml-models kodosi-desktop-integration
        kodosi-canvas-web kodosi-terminal-kernel kodosi-runtime
    LUPDATE_TARGET kodosi-translations-check
    OPTIONS -no-obsolete -locations none
    NO_GLOBAL_TARGET
)
add_dependencies(kodosi-translations-check kodosi-translations-check-copy)
qt_add_lrelease(
    TS_FILES ${KODOSI_TS_FILES} "${KODOSI_PLURALS_TS_FILE}"
    QM_FILES_OUTPUT_VARIABLE KODOSI_QM_FILES
    LRELEASE_TARGET kodosi-translations-release
    NO_GLOBAL_TARGET
)
qt_add_resources(kodosi-qt kodosi-fonts
    PREFIX /kodosi/fonts
    BASE "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts"
    BIG_RESOURCES
    FILES
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNF-Regular.otf"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNF-Medium.otf"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNF-SemiBold.otf"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNF-Bold.otf"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNF-Heavy.otf"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNFMono-Regular.ttf"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNFMono-Bold.ttf"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNFMono-Italic.ttf"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/fonts/KodosiNFMono-BoldItalic.ttf"
)
qt_add_resources(kodosi-qt kodosi-canvas
    PREFIX /kodosi/canvas
    BASE "${KODOSI_RUNTIME_ROOT}/clients/assets/canvas"
    FILES
        "${KODOSI_RUNTIME_ROOT}/clients/assets/canvas/selection.js"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/canvas/still.js"
        "${KODOSI_RUNTIME_ROOT}/clients/assets/canvas/typing.js"
)
qt_add_resources(kodosi-qt kodosi-translations
    PREFIX /i18n
    BASE "${CMAKE_CURRENT_BINARY_DIR}"
    FILES ${KODOSI_QM_FILES}
)
set(KODOSI_QT_LANGUAGES "")
foreach(language IN LISTS KODOSI_LANGUAGES)
    if(EXISTS "${QT6_INSTALL_PREFIX}/${QT6_INSTALL_TRANSLATIONS}/qtbase_${language}.qm")
        list(APPEND KODOSI_QT_LANGUAGES "${language}")
    endif()
endforeach()
string(REPLACE "_" "-" KODOSI_CHROMIUM_LANGUAGES "en-US;${KODOSI_LANGUAGES}")

target_compile_definitions(kodosi-runtime
    PUBLIC
        QT_ENABLE_STRICT_MODE_UP_TO=0x060C00
        QT_NO_CAST_FROM_ASCII
)
target_compile_definitions(kodosi-qt PRIVATE KODOSI_VERSION="${PROJECT_VERSION}")
foreach(target kodosi-runtime kodosi-application kodosi-desktop-integration kodosi-terminal-kernel kodosi-canvas-web kodosi-qt)
    target_compile_options(${target} PRIVATE "$<$<COMPILE_LANGUAGE:CXX>:${KODOSI_COMPILE_OPTIONS}>")
endforeach()

add_custom_target(kodosi-qt-host-program ALL
    COMMAND "${CMAKE_COMMAND}" -E copy_if_different "${KODOSI_RUNTIME_CLI}"
        "$<TARGET_FILE_DIR:kodosi-qt>/${KODOSI_RUNTIME_CLI_NAME}"
    COMMAND "${CMAKE_COMMAND}" -E copy_if_different "${KODOSI_SCREEN_HELPER}"
        "$<TARGET_FILE_DIR:kodosi-qt>/${KODOSI_SCREEN_HELPER_NAME}"
    COMMAND "${CMAKE_COMMAND}" -E copy_if_different "${KODOSI_DESKTOP_HELPER}" "${KODOSI_DESKTOP_DIGEST}"
        "$<TARGET_FILE_DIR:kodosi-qt>"
    COMMAND "${CMAKE_COMMAND}" -E copy_if_different "${KODOSI_AGENT_BROWSER}"
        "$<TARGET_FILE_DIR:kodosi-qt>/${KODOSI_AGENT_BROWSER_NAME}"
    # The same exact copy as in kodosi-views-build: a page file that is gone leaves the app's folder too.
    COMMAND "${Python3_EXECUTABLE}" "${KODOSI_RUNTIME_ROOT}/scripts/dev/build-views.py" documents
        --output-dir "$<TARGET_FILE_DIR:kodosi-qt>/DocumentViews"
    COMMAND "${Python3_EXECUTABLE}" "${KODOSI_RUNTIME_ROOT}/scripts/dev/build-views.py" notes
        --output-dir "$<TARGET_FILE_DIR:kodosi-qt>/NotesViews"
    COMMAND "${Python3_EXECUTABLE}" "${KODOSI_RUNTIME_ROOT}/scripts/dev/build-views.py" code
        --output-dir "$<TARGET_FILE_DIR:kodosi-qt>/CodeViews"
    COMMENT "Placing the kodosi program, Kodosi Screen, agent-browser and the views next to the app"
    VERBATIM
)
add_dependencies(kodosi-qt-host-program kodosi-qt kodosi-runtime-library-build kodosi-screen-helper-build
    kodosi-desktop-helper-build kodosi-agent-browser-build kodosi-views-build)

kodosi_install(kodosi-qt)

