cmake_minimum_required(VERSION 4.5)

file(STRINGS "${CMAKE_CURRENT_SOURCE_DIR}/../../VERSION" KODOSI_PRODUCT_VERSION LIMIT_COUNT 1)
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${CMAKE_CURRENT_SOURCE_DIR}/../../VERSION")

project(
    KodosiQT
    VERSION ${KODOSI_PRODUCT_VERSION}
    DESCRIPTION "Cross-platform Qt Quick desktop client for Kodosi"
    LANGUAGES CXX
)

set(CMAKE_CXX_STANDARD 23)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_DISABLE_FIND_PACKAGE_WrapVulkanHeaders TRUE)
file(READ "${CMAKE_CURRENT_SOURCE_DIR}/dependencies.lock.json" KODOSI_DEPENDENCIES)
string(JSON KODOSI_QT_VERSION GET "${KODOSI_DEPENDENCIES}" frameworks qt version)
string(JSON KODOSI_QT_WEBENGINE_VERSION GET "${KODOSI_DEPENDENCIES}" frameworks qtwebengine version)
set_property(
    DIRECTORY
    APPEND
    PROPERTY CMAKE_CONFIGURE_DEPENDS "${CMAKE_CURRENT_SOURCE_DIR}/dependencies.lock.json"
)
set(KODOSI_RUNTIME_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../..")
set(KODOSI_GHOSTTY_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../third_party/ghostty")
include(cmake/${CMAKE_SYSTEM_NAME}.cmake)
include(cmake/Evidence.cmake)

set(QT_NO_PRIVATE_MODULE_WARNING ON)
find_package(
    Qt6 ${KODOSI_QT_VERSION}
    EXACT
    REQUIRED
    COMPONENTS Core Gui GuiPrivate LinguistTools Multimedia Network Qml Quick QuickControls2 QuickPrivate ShaderTools Test WebChannelQuick
        WebEngineCore WebEngineQuick Widgets ${KODOSI_PLATFORM_QT_COMPONENTS}
)
include(cmake/FFmpeg.cmake)
find_package(Threads REQUIRED)
find_package(Python3 3.12 REQUIRED COMPONENTS Interpreter)

set(KODOSI_RUNTIME_MANIFEST "${KODOSI_RUNTIME_ROOT}/runtime/Cargo.toml")
set(KODOSI_RUNTIME_BUNDLE_ROOT "${CMAKE_CURRENT_BINARY_DIR}/runtime-library")
if(CMAKE_BUILD_TYPE STREQUAL "Release")
    set(KODOSI_RUST_PROFILE "dist")
else()
    set(KODOSI_RUST_PROFILE "dev")
endif()
set(KODOSI_RUNTIME_BUNDLE
    "${KODOSI_RUNTIME_BUNDLE_ROOT}/${KODOSI_RUST_TARGET}/${KODOSI_RUST_PROFILE}")
set(KODOSI_RUNTIME_HEADER_DIR "${KODOSI_RUNTIME_BUNDLE}/include")
set(KODOSI_RUNTIME_ARCHIVE "${KODOSI_RUNTIME_BUNDLE}/${KODOSI_RUNTIME_ARCHIVE_NAME}")
set(KODOSI_RUNTIME_CLI "${KODOSI_RUNTIME_BUNDLE}/${KODOSI_RUNTIME_CLI_NAME}")
file(MAKE_DIRECTORY "${KODOSI_RUNTIME_BUNDLE_ROOT}")
set(KODOSI_GHOSTTY_VT_ROOT "${KODOSI_GHOSTTY_ROOT}/Vendor/GhosttyVt/${KODOSI_GHOSTTY_LAYOUT}")
set(KODOSI_CARGO_ENVIRONMENT "KODOSI_GHOSTTY_DIR=${KODOSI_GHOSTTY_ROOT}")
if(CMAKE_BUILD_TYPE STREQUAL "Release")
    execute_process(
        COMMAND
            "${Python3_EXECUTABLE}"
            "${CMAKE_CURRENT_SOURCE_DIR}/scripts/release/source-date-epoch.py"
            --source-root "${CMAKE_CURRENT_SOURCE_DIR}"
        OUTPUT_VARIABLE KODOSI_SOURCE_DATE_EPOCH
        OUTPUT_STRIP_TRAILING_WHITESPACE
        COMMAND_ERROR_IS_FATAL ANY
    )
    if(NOT KODOSI_SOURCE_DATE_EPOCH MATCHES "^[0-9]+$")
        message(FATAL_ERROR "SOURCE_DATE_EPOCH could not be derived from source HEAD")
    endif()
    list(APPEND KODOSI_CARGO_ENVIRONMENT "SOURCE_DATE_EPOCH=${KODOSI_SOURCE_DATE_EPOCH}")
    if(WIN32)
        set(KODOSI_BUILD_HOME "$ENV{USERPROFILE}")
        list(APPEND KODOSI_CARGO_ENVIRONMENT
            "CFLAGS=/d1trimfile:${KODOSI_BUILD_HOME}"
            "CXXFLAGS=/d1trimfile:${KODOSI_BUILD_HOME}"
        )
    else()
        set(KODOSI_BUILD_HOME "$ENV{HOME}")
    endif()
    list(APPEND KODOSI_CARGO_ENVIRONMENT "CARGO_ENCODED_RUSTFLAGS=--remap-path-prefix=${KODOSI_BUILD_HOME}=~")
endif()

if(NOT EXISTS "${KODOSI_RUNTIME_MANIFEST}")
    message(FATAL_ERROR "Kodosi runtime manifest not found: ${KODOSI_RUNTIME_MANIFEST}")
endif()
if(NOT EXISTS "${KODOSI_GHOSTTY_ROOT}/${KODOSI_GHOSTTY_REF}")
    message(FATAL_ERROR "Ghostty integration not found: ${KODOSI_GHOSTTY_ROOT}")
endif()

add_custom_target(kodosi-runtime-library-build
    COMMAND
        "${CMAKE_COMMAND}" -E env ${KODOSI_CARGO_ENVIRONMENT}
        "${Python3_EXECUTABLE}" "${KODOSI_RUNTIME_ROOT}/scripts/dev/build-runtime-library.py"
        --manifest "${KODOSI_RUNTIME_MANIFEST}"
        --output-dir "${KODOSI_RUNTIME_BUNDLE_ROOT}"
        --target "${KODOSI_RUST_TARGET}"
        --profile "${KODOSI_RUST_PROFILE}"
        --program
    BYPRODUCTS
        "${KODOSI_RUNTIME_ARCHIVE}"
        "${KODOSI_RUNTIME_HEADER_DIR}/kodosi_runtime.h"
        "${KODOSI_RUNTIME_CLI}"
    COMMENT "Building the Kodosi runtime and the kodosi program"
    WORKING_DIRECTORY "${KODOSI_RUNTIME_ROOT}"
    VERBATIM
)

add_library(kodosi-rust-runtime STATIC IMPORTED GLOBAL)
add_library(Kodosi::RustRuntime ALIAS kodosi-rust-runtime)
add_library(kodosi-ghostty-vt STATIC IMPORTED GLOBAL)
set_target_properties(kodosi-ghostty-vt PROPERTIES
    IMPORTED_LOCATION "${KODOSI_GHOSTTY_VT_ROOT}/lib/${KODOSI_GHOSTTY_VT_ARCHIVE_NAME}"
    INTERFACE_INCLUDE_DIRECTORIES "${KODOSI_GHOSTTY_VT_ROOT}/include"
    INTERFACE_COMPILE_DEFINITIONS GHOSTTY_STATIC
)
file(MAKE_DIRECTORY "${KODOSI_RUNTIME_HEADER_DIR}")
set_target_properties(kodosi-rust-runtime PROPERTIES
    IMPORTED_LOCATION "${KODOSI_RUNTIME_ARCHIVE}"
    INTERFACE_INCLUDE_DIRECTORIES "${KODOSI_RUNTIME_HEADER_DIR}"
    INTERFACE_LINK_LIBRARIES "kodosi-ghostty-vt;${KODOSI_RUNTIME_SYSTEM_LIBRARIES}"
    INTERFACE_LINK_OPTIONS "${KODOSI_RUNTIME_LINK_OPTIONS}"
)
add_dependencies(kodosi-rust-runtime kodosi-runtime-library-build)

set(KODOSI_AGENT_BROWSER_DIR "${PROJECT_BINARY_DIR}/generated/agent-browser")
set(KODOSI_AGENT_BROWSER "${KODOSI_AGENT_BROWSER_DIR}/bin/${KODOSI_AGENT_BROWSER_NAME}")
set(agent_browser_notices "")
if(CMAKE_BUILD_TYPE STREQUAL "Release")
    set(agent_browser_notices --notices "${KODOSI_AGENT_BROWSER_DIR}/notices")
endif()
set(KODOSI_DOCUMENT_VIEWS "${PROJECT_BINARY_DIR}/generated/DocumentViews")
set(KODOSI_NOTES_VIEWS "${PROJECT_BINARY_DIR}/generated/NotesViews")
set(KODOSI_CODE_VIEWS "${PROJECT_BINARY_DIR}/generated/CodeViews")
add_custom_target(kodosi-views-build ALL
    COMMAND
        "${Python3_EXECUTABLE}" "${KODOSI_RUNTIME_ROOT}/scripts/dev/build-views.py" documents
        --output-dir "${KODOSI_DOCUMENT_VIEWS}"
    COMMAND
        "${Python3_EXECUTABLE}" "${KODOSI_RUNTIME_ROOT}/scripts/dev/build-views.py" notes
        --output-dir "${KODOSI_NOTES_VIEWS}"
    COMMAND
        "${Python3_EXECUTABLE}" "${KODOSI_RUNTIME_ROOT}/scripts/dev/build-views.py" code
        --output-dir "${KODOSI_CODE_VIEWS}"
    COMMENT "Building document, notes and code views"
    VERBATIM
)
add_custom_target(kodosi-agent-browser-build ALL
    COMMAND
        "${CMAKE_COMMAND}" -E env ${KODOSI_CARGO_ENVIRONMENT}
        "${Python3_EXECUTABLE}" "${KODOSI_RUNTIME_ROOT}/scripts/dev/build-agent-browser.py"
        --target "${KODOSI_RUST_TARGET}"
        --output-dir "${KODOSI_AGENT_BROWSER_DIR}/bin"
        ${agent_browser_notices}
    BYPRODUCTS "${KODOSI_AGENT_BROWSER}"
    COMMENT "Building the pinned agent-browser"
    WORKING_DIRECTORY "${KODOSI_RUNTIME_ROOT}"
    VERBATIM
)

set(KODOSI_SCREEN_HELPER_DIR "${PROJECT_BINARY_DIR}/generated/screen-helper")
set(KODOSI_SCREEN_HELPER_NAME "kodosi-screen${CMAKE_EXECUTABLE_SUFFIX}")
set(KODOSI_SCREEN_HELPER "${KODOSI_SCREEN_HELPER_DIR}/bin/${KODOSI_SCREEN_HELPER_NAME}")
set(screen_helper_args "")
if(CMAKE_BUILD_TYPE STREQUAL "Release")
    set(screen_helper_args --notices "${KODOSI_SCREEN_HELPER_DIR}/notices")
else()
    set(screen_helper_args --debug)
endif()
add_custom_target(kodosi-screen-helper-build ALL
    COMMAND
        "${CMAKE_COMMAND}" -E env ${KODOSI_CARGO_ENVIRONMENT}
        "${Python3_EXECUTABLE}" "${KODOSI_RUNTIME_ROOT}/libs/screen/scripts/build-helper.py"
        --target "${KODOSI_RUST_TARGET}"
        --output-dir "${KODOSI_SCREEN_HELPER_DIR}/bin"
        ${screen_helper_args}
    BYPRODUCTS "${KODOSI_SCREEN_HELPER}"
    COMMENT "Building Kodosi Screen"
    WORKING_DIRECTORY "${KODOSI_RUNTIME_ROOT}"
    VERBATIM
)
if(CMAKE_BUILD_TYPE STREQUAL "Release")
    install(PROGRAMS "${KODOSI_SCREEN_HELPER}" DESTINATION "${CMAKE_INSTALL_BINDIR}")
endif()

set(KODOSI_DESKTOP_DIR "${PROJECT_BINARY_DIR}/generated/desktop-helper")
set(KODOSI_DESKTOP_NAME "kodosi-desktop${CMAKE_EXECUTABLE_SUFFIX}")
set(KODOSI_DESKTOP_HELPER "${KODOSI_DESKTOP_DIR}/bin/${KODOSI_DESKTOP_NAME}")
set(KODOSI_DESKTOP_DIGEST "${KODOSI_DESKTOP_DIR}/bin/kodosi-desktop.sha256")
if(CMAKE_BUILD_TYPE STREQUAL "Release")
    set(desktop_args --notices "${KODOSI_DESKTOP_DIR}/notices")
    install(PROGRAMS "${KODOSI_DESKTOP_HELPER}" DESTINATION "${CMAKE_INSTALL_BINDIR}")
    install(FILES "${KODOSI_DESKTOP_DIGEST}" DESTINATION "${CMAKE_INSTALL_BINDIR}")
else()
    set(desktop_args --debug)
endif()
add_custom_target(kodosi-desktop-helper-build ALL
    COMMAND
        "${CMAKE_COMMAND}" -E env ${KODOSI_CARGO_ENVIRONMENT}
        "${Python3_EXECUTABLE}" "${KODOSI_RUNTIME_ROOT}/scripts/dev/build-desktop-helper.py"
        --target "${KODOSI_RUST_TARGET}" --output-dir "${KODOSI_DESKTOP_DIR}/bin" ${desktop_args}
    BYPRODUCTS "${KODOSI_DESKTOP_HELPER}" "${KODOSI_DESKTOP_DIGEST}"
    COMMENT "Building the pinned desktop control helper"
    WORKING_DIRECTORY "${KODOSI_RUNTIME_ROOT}"
    VERBATIM
)

if(CMAKE_BUILD_TYPE STREQUAL "Release")
    set(KODOSI_SOURCE_IDENTITY
        "${CMAKE_CURRENT_BINARY_DIR}/generated/source-identity.json"
    )
    add_custom_target(kodosi-source-identity ALL
        COMMAND
            "${Python3_EXECUTABLE}"
            "${CMAKE_CURRENT_SOURCE_DIR}/scripts/release/generate-source-identity.py"
            --source-root "${CMAKE_CURRENT_SOURCE_DIR}"
            --output "${KODOSI_SOURCE_IDENTITY}"
        BYPRODUCTS "${KODOSI_SOURCE_IDENTITY}"
        COMMENT "Capturing the Kodosi package source identity"
        VERBATIM
    )
endif()

qt_standard_project_setup(REQUIRES ${KODOSI_QT_VERSION})

include(CTest)
add_subdirectory(src)

if(BUILD_TESTING)
    add_subdirectory(tests)
endif()
