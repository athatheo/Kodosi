if(NOT (CMAKE_CXX_COMPILER_ID STREQUAL "GNU" AND CMAKE_CXX_COMPILER_VERSION VERSION_GREATER_EQUAL 14))
    message(FATAL_ERROR "Build the Linux client with GCC 14 or later, not ${CMAKE_CXX_COMPILER_ID} "
        "${CMAKE_CXX_COMPILER_VERSION}: remove ${CMAKE_BINARY_DIR} and build again with CC=gcc-14 and CXX=g++-14")
endif()

set(CMAKE_INSTALL_BINDIR "lib/kodosi/bin" CACHE PATH "" FORCE)
set(CMAKE_INSTALL_LIBDIR "lib/kodosi/lib" CACHE PATH "" FORCE)
set(QT_DEPLOY_BIN_DIR "lib/kodosi/bin" CACHE STRING "" FORCE)
set(QT_DEPLOY_LIB_DIR "lib/kodosi/lib" CACHE STRING "" FORCE)
set(QT_DEPLOY_PLUGINS_DIR "lib/kodosi/plugins" CACHE STRING "" FORCE)
set(QT_DEPLOY_QML_DIR "lib/kodosi/qml" CACHE STRING "" FORCE)
set(QT_DEPLOY_LIBEXEC_DIR "lib/kodosi/libexec" CACHE STRING "" FORCE)
set(QT_DEPLOY_DATA_DIR "lib/kodosi" CACHE STRING "" FORCE)
set(QT_DEPLOY_TRANSLATIONS_DIR "lib/kodosi/translations" CACHE STRING "" FORCE)

set(KODOSI_PLATFORM_QT_COMPONENTS DBus WaylandClient)
# The Wayland scanner writes the code of a protocol in C.
enable_language(C)
find_package(X11 REQUIRED)
if(NOT X11_Xext_FOUND)
    message(FATAL_ERROR "Install libxext-dev.")
endif()
set(KODOSI_RUST_TARGET "x86_64-unknown-linux-gnu")
set(KODOSI_RUNTIME_ARCHIVE_NAME "libkodosi_ffi_c.a")
set(KODOSI_RUNTIME_CLI_NAME "kodosi")
set(KODOSI_AGENT_BROWSER_NAME "agent-browser")
set(KODOSI_GHOSTTY_REF "LinuxGhostty.ref")
set(KODOSI_GHOSTTY_LAYOUT "linux-x86_64")
set(KODOSI_GHOSTTY_VT_ARCHIVE_NAME "libghostty-vt.a")
set(KODOSI_RUNTIME_SYSTEM_LIBRARIES Threads::Threads ${CMAKE_DL_LIBS} util rt m)
set(KODOSI_RUNTIME_LINK_OPTIONS "")
if(CMAKE_BUILD_TYPE STREQUAL "Debug")
    find_program(KODOSI_MOLD_LINKER ld.mold)
    find_program(KODOSI_LLD_LINKER ld.lld)
    if(KODOSI_MOLD_LINKER)
        add_link_options(-fuse-ld=mold)
    elseif(KODOSI_LLD_LINKER)
        add_link_options(-fuse-ld=lld)
    endif()
    if(NOT CMAKE_CXX_COMPILER_LAUNCHER AND NOT CMAKE_C_COMPILER_LAUNCHER)
        find_program(KODOSI_COMPILER_CACHE NAMES sccache ccache)
        if(KODOSI_COMPILER_CACHE)
            set(CMAKE_C_COMPILER_LAUNCHER "${KODOSI_COMPILER_CACHE}")
            set(CMAKE_CXX_COMPILER_LAUNCHER "${KODOSI_COMPILER_CACHE}")
        endif()
    endif()
endif()
set(KODOSI_COMPILE_OPTIONS -Wall -Wextra -Wpedantic -Werror)
set(KODOSI_PLATFORM_SOURCES
    platform/linux/FreedesktopNotificationDriver.cpp
    platform/linux/FreedesktopNotificationDriver.hpp
    platform/linux/IdleWatch.hpp
    platform/linux/LinuxPresenceSource.cpp
    platform/linux/LinuxPresenceSource.hpp
    platform/linux/X11IdleWatch.cpp
)
set(KODOSI_PLATFORM_LIBRARIES Qt6::DBus Qt6::WaylandClient X11::X11 X11::Xext)
set(KODOSI_QT_SBOM_MODULES qtbase qtdeclarative qtsvg qtwayland qtpositioning qtwebchannel qtmultimedia)
set(KODOSI_PROVIDER_ICON_LICENSE_DIR share/licenses/kodosi-qt/provider-icons)
set(KODOSI_NATIVE_LICENSE_MANIFEST "${PROJECT_SOURCE_DIR}/packaging/licenses/native-license-evidence.json")

find_program(DBUS_RUN_SESSION_EXECUTABLE dbus-run-session REQUIRED)
set(KODOSI_TEST_LAUNCHER "${DBUS_RUN_SESSION_EXECUTABLE}" --)
set(KODOSI_TEST_ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_QUICK_BACKEND=software")
set(KODOSI_TEST_ENVIRONMENT_MODIFICATION "")

function(kodosi_install app)
    install(TARGETS ${app} RUNTIME DESTINATION lib/kodosi/bin)
    qt_generate_deploy_qml_app_script(
        TARGET ${app}
        OUTPUT_SCRIPT deploy_script
        NO_TRANSLATIONS
        NO_UNSUPPORTED_PLATFORM_ERROR
        EXCLUDE_PLUGIN_TYPES position multimedia
    )
    set(private_deploy_script "${CMAKE_CURRENT_BINARY_DIR}/deploy-kodosi-private-runtime.cmake")
    list(JOIN KODOSI_QT_LANGUAGES " " qt_languages)
    list(JOIN KODOSI_CHROMIUM_LANGUAGES "|" chromium_languages)
    file(GENERATE
        OUTPUT "${private_deploy_script}"
        CONTENT "set(QT_DEPLOY_PLUGINS_DIR lib/kodosi/plugins)
set(QT_DEPLOY_QML_DIR lib/kodosi/qml)
set(QT_DEPLOY_LIBEXEC_DIR lib/kodosi/libexec)
set(QT_DEPLOY_DATA_DIR lib/kodosi)
set(QT_DEPLOY_TRANSLATIONS_DIR lib/kodosi/translations)
include(\"${deploy_script}\")
foreach(folder bin libexec)
    qt6_deploy_qt_conf(\"\${QT_DEPLOY_PREFIX}/lib/kodosi/\${folder}/qt.conf\"
        PREFIX ../../..
        BIN_DIR lib/kodosi/bin
        LIB_DIR lib/kodosi/lib
        PLUGINS_DIR lib/kodosi/plugins
        QML_DIR lib/kodosi/qml
        LIBEXEC_DIR lib/kodosi/libexec
        DATA_DIR lib/kodosi
        TRANSLATIONS_DIR lib/kodosi/translations
    )
endforeach()
qt_deploy_translations(LOCALES ${qt_languages} CATALOGS qtbase qtdeclarative)
file(GLOB locales \"\${QT_DEPLOY_PREFIX}/lib/kodosi/translations/qtwebengine_locales/*.pak\")
list(FILTER locales EXCLUDE REGEX \"/(${chromium_languages})[.]pak$\")
file(REMOVE \${locales})
"
    )
    install(SCRIPT "${private_deploy_script}")
    install(
        FILES
            "$<TARGET_FILE:Qt6::QOffscreenIntegrationPlugin>"
            "$<TARGET_FILE:Qt6::QWaylandIntegrationPlugin>"
        DESTINATION lib/kodosi/plugins/platforms
    )
    install(
        FILES
            "$<TARGET_FILE:Qt6::QGtk3ThemePlugin>"
            "$<TARGET_FILE:Qt6::QXdgDesktopPortalThemePlugin>"
        DESTINATION lib/kodosi/plugins/platformthemes
    )
    install(
        FILES "$<TARGET_FILE:Qt6::QWaylandEglClientBufferPlugin>"
        DESTINATION lib/kodosi/plugins/wayland-graphics-integration-client
    )
    install(
        FILES
            "$<TARGET_FILE:Qt6::QWaylandWlShellIntegrationPlugin>"
            "$<TARGET_FILE:Qt6::QWaylandXdgShellIntegrationPlugin>"
        DESTINATION lib/kodosi/plugins/wayland-shell-integration
    )

    install(
        FILES "${PROJECT_SOURCE_DIR}/packaging/linux/com.kodosi.Kodosi.desktop"
        DESTINATION share/applications
    )
    install(
        FILES "${PROJECT_SOURCE_DIR}/packaging/linux/com.kodosi.Kodosi.metainfo.xml"
        DESTINATION share/metainfo
    )
    install(
        DIRECTORY "${PROJECT_SOURCE_DIR}/packaging/linux/icons/"
        DESTINATION share/icons/hicolor
    )
    install(
        FILES "${PROJECT_SOURCE_DIR}/packaging/linux/NATIVE-DESKTOP-INTEGRATION-NOTICE.txt"
        DESTINATION share/doc/kodosi
    )
    kodosi_install_evidence(share/doc/kodosi)
    install(
        FILES "${KODOSI_GHOSTTY_ROOT}/ThirdPartyNotices/linux-vt-inventory.json"
        DESTINATION share/doc/kodosi/ghostty
    )
    if(CMAKE_BUILD_TYPE STREQUAL "Release")
        add_custom_target(kodosi-native-license-evidence ALL
            COMMAND
                "${Python3_EXECUTABLE}"
                "${PROJECT_SOURCE_DIR}/scripts/release/verify-native-license-evidence.py"
                --manifest "${KODOSI_NATIVE_LICENSE_MANIFEST}"
                --license-root "${PROJECT_SOURCE_DIR}/packaging/licenses"
                --qt-root "${QT6_INSTALL_PREFIX}"
                --dependencies "${PROJECT_SOURCE_DIR}/dependencies.lock.json"
            COMMENT "Verifying Qt ${KODOSI_QT_VERSION} and ICU 73.2 license/SBOM evidence"
            VERBATIM
        )
        install(
            DIRECTORY "${PROJECT_SOURCE_DIR}/packaging/licenses/icu/73.2/"
            DESTINATION share/doc/kodosi/icu
        )
        install(
            FILES "${KODOSI_NATIVE_LICENSE_MANIFEST}"
            DESTINATION share/doc/kodosi/provenance
        )
    endif()
    install(
        PROGRAMS
            "${PROJECT_SOURCE_DIR}/packaging/linux/kodosi"
            "${PROJECT_SOURCE_DIR}/packaging/linux/kodosi-qt"
        DESTINATION bin
    )
    if(CMAKE_BUILD_TYPE STREQUAL "Release")
        install(
            PROGRAMS "${KODOSI_RUNTIME_CLI}" "${KODOSI_AGENT_BROWSER}"
            DESTINATION lib/kodosi/bin
        )
        install(DIRECTORY "${KODOSI_DOCUMENT_VIEWS}/" DESTINATION lib/kodosi/bin/DocumentViews)
        install(
            DIRECTORY "${KODOSI_AGENT_BROWSER_DIR}/notices/"
            DESTINATION share/doc/kodosi/agent-browser
        )
    endif()
endfunction()

set(CPACK_PACKAGE_NAME "kodosi")
set(CPACK_PACKAGE_VENDOR "Kodosi")
set(CPACK_PACKAGE_CONTACT "support@kodosi.com")
set(CPACK_PACKAGE_DESCRIPTION_SUMMARY
    "Shared terminals and projects for people and their coding agents"
)
set(CPACK_PACKAGE_VERSION "${PROJECT_VERSION}")
set(CPACK_PACKAGING_INSTALL_PREFIX "/usr")
set(CPACK_GENERATOR "TGZ;DEB")
set(CPACK_DEBIAN_FILE_NAME DEB-DEFAULT)
set(CPACK_DEBIAN_PACKAGE_SECTION "devel")
set(CPACK_DEBIAN_PACKAGE_PRIORITY "optional")
set(CPACK_DEBIAN_PACKAGE_SHLIBDEPS OFF)
set(CPACK_DEBIAN_PACKAGE_DEPENDS
    "libc6 (>= 2.39), libstdc++6, libgcc-s1, desktop-file-utils, libasound2t64, libatk1.0-0t64, libbrotli1, libcairo-gobject2, libcairo2, libdbus-1-3, libdrm2, libegl1, libexpat1, libfontconfig1, libfreetype6, libgbm1, libgdk-pixbuf-2.0-0, libgl1, libglib2.0-0t64, libgssapi-krb5-2, libgtk-3-0t64, libharfbuzz0b, libnspr4, libnss3, libopengl0, libpango-1.0-0, libpangocairo-1.0-0, libpipewire-0.3-0t64, libpulse0, libudev1, libwayland-client0, libwayland-cursor0, libwayland-egl1, libx11-6, libx11-xcb1, libxcb-cursor0, libxcb-dri3-0, libxcb-glx0, libxcb-icccm4, libxcb-image0, libxcb-keysyms1, libxcb-randr0, libxcb-render-util0, libxcb-render0, libxcb-shape0, libxcb-shm0, libxcb-sync1, libxcb-util1, libxcb-xfixes0, libxcb-xkb1, libxcb1, libxcomposite1, libxdamage1, libxext6, libxfixes3, libxkbcommon-x11-0, libxkbcommon0, libxkbfile1, libxrandr2, libxtst6, libzstd1, xdg-desktop-portal, xdg-utils, zlib1g"
)
set(CPACK_DEBIAN_PACKAGE_RECOMMENDS "libva-drm2, va-driver-all")
set(CPACK_DEBIAN_PACKAGE_HOMEPAGE "https://kodosi.com")
set(CPACK_ARCHIVE_FILE_NAME
    "kodosi-${PROJECT_VERSION}-linux-x86_64"
)
set(CPACK_THREADS 1)
set(CPACK_KODOSI_LINUX_PACKAGING "${PROJECT_SOURCE_DIR}/packaging/linux")
set(CPACK_PRE_BUILD_SCRIPTS "${PROJECT_SOURCE_DIR}/cmake/AptRepository.cmake" "${PROJECT_SOURCE_DIR}/cmake/AppArmor.cmake")
set(CPACK_DEBIAN_PACKAGE_CONTROL_EXTRA
    "${PROJECT_SOURCE_DIR}/packaging/linux/conffiles"
    "${PROJECT_SOURCE_DIR}/packaging/linux/postinst"
)
set(CPACK_DEBIAN_PACKAGE_CONTROL_STRICT_PERMISSION ON)
include(CPack)
