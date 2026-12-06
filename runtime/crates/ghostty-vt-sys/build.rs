use sha2::{Digest as _, Sha256};
use std::{
    env,
    fmt::Write as _,
    fs,
    io::Read as _,
    path::{Path, PathBuf},
};

const GHOSTTY_LOCK: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../third_party/ghostty/Ghostty.lock"
));
const EXPECTED_OPTIMIZE: &str = "ReleaseFast";
const NATIVE_BUILD: &str = "NativeBuild.env";

fn main() {
    println!("cargo::rerun-if-env-changed=KODOSI_GHOSTTY_CHECK_ONLY");
    if env::var_os("KODOSI_GHOSTTY_CHECK_ONLY").is_some() {
        return;
    }
    println!("cargo::rerun-if-env-changed=KODOSI_GHOSTTY_DIR");
    println!("cargo::rerun-if-env-changed=KODOSI_WORKING_TREE_VALIDATION");
    println!("cargo::rerun-if-changed=../../../third_party/ghostty/Ghostty.lock");
    let target = env::var("TARGET").expect("Cargo target triple");
    let artifact = target_artifact(&target);

    let root = env::var_os("KODOSI_GHOSTTY_DIR")
        .filter(|path| !path.is_empty())
        .map_or_else(default_ghostty_dir, PathBuf::from);
    let platform_ref = root.join(artifact.platform_ref);
    let provenance = root.join(artifact.provenance);
    let artifact_dir = root.join(artifact.library_dir);
    let archive = artifact_dir.join(artifact.archive);
    let metadata = fs::read_to_string(&provenance)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", provenance.display()));
    let working_tree = env::var("KODOSI_WORKING_TREE_VALIDATION").as_deref() == Ok("1");
    let expected_ghostty_commit = if working_tree {
        metadata_value(&metadata, "ghostty_commit", &provenance)
    } else {
        lock_value(artifact.commit_lock_key)
    };
    let expected_archive_digest = if working_tree {
        metadata_value(&metadata, artifact.metadata_digest_key, &provenance)
    } else {
        lock_value(artifact.archive_lock_key)
    };
    if working_tree {
        println!(
            "cargo::warning=Non-publishable Ghostty working-tree validation at {expected_ghostty_commit}"
        );
    }
    require_platform_ref(
        &platform_ref,
        expected_ghostty_commit,
        artifact.commit_lock_key,
    );

    println!("cargo::rerun-if-changed={}", platform_ref.display());
    println!("cargo::rerun-if-changed={}", provenance.display());
    println!("cargo::rerun-if-changed={}", archive.display());

    require_metadata(
        &metadata,
        "ghostty_commit",
        expected_ghostty_commit,
        &provenance,
    );
    let zig_target = match artifact.zig_target {
        ZigTarget::Fixed(target) => target.to_owned(),
        ZigTarget::NativeBuild { key, suffix } => {
            let native_build = root.join(NATIVE_BUILD);
            println!("cargo::rerun-if-changed={}", native_build.display());
            let options = fs::read_to_string(&native_build).unwrap_or_else(|error| {
                panic!("failed to read {}: {error}", native_build.display())
            });
            format!("{}{suffix}", metadata_value(&options, key, &native_build))
        }
    };
    require_metadata(&metadata, "vt_target", &zig_target, &provenance);
    require_metadata(&metadata, "vt_cpu", "baseline", &provenance);
    require_metadata(&metadata, "vt_optimize", EXPECTED_OPTIMIZE, &provenance);
    assert!(
        archive.is_file(),
        "missing vendored VT archive: {}",
        archive.display()
    );
    let metadata_digest = metadata_value(&metadata, artifact.metadata_digest_key, &provenance);
    assert_eq!(metadata_digest, expected_archive_digest);
    let actual_digest = sha256_file(&archive);
    assert_eq!(
        actual_digest,
        expected_archive_digest,
        "{} digest must match {} in Ghostty.lock",
        archive.display(),
        artifact.archive_lock_key
    );

    println!("cargo::rustc-link-search=native={}", artifact_dir.display());

    println!(
        "cargo::rustc-link-lib=static:-bundle={}",
        artifact.link_name
    );
    for library in artifact.system_libraries {
        println!("cargo::rustc-link-lib={library}");
    }
}

enum ZigTarget {
    Fixed(&'static str),
    NativeBuild {
        key: &'static str,
        suffix: &'static str,
    },
}

struct TargetArtifact {
    platform_ref: &'static str,
    provenance: &'static str,
    library_dir: &'static str,
    zig_target: ZigTarget,
    commit_lock_key: &'static str,
    archive_lock_key: &'static str,
    metadata_digest_key: &'static str,
    archive: &'static str,
    link_name: &'static str,
    system_libraries: &'static [&'static str],
}

fn target_artifact(target: &str) -> TargetArtifact {
    match target {
        "aarch64-apple-darwin" => TargetArtifact {
            platform_ref: "MacOSGhostty.ref",
            provenance: "Vendor/libghostty.version",
            library_dir: "Vendor/GhosttyVt/macos-arm64/lib",
            zig_target: ZigTarget::NativeBuild {
                key: "GHOSTTY_BUILD_MACOS_TARGET",
                suffix: "",
            },
            commit_lock_key: "macos_ghostty_commit",
            archive_lock_key: "macos_arm64_archive_sha256",
            metadata_digest_key: "combined_archive_sha256",
            archive: "libghostty-vt.a",
            link_name: "ghostty-vt",
            system_libraries: &["c++"],
        },
        "x86_64-unknown-linux-gnu" => TargetArtifact {
            platform_ref: "LinuxGhostty.ref",
            provenance: "Vendor/GhosttyVt/linux-x86_64.version",
            library_dir: "Vendor/GhosttyVt/linux-x86_64/lib",
            zig_target: ZigTarget::Fixed("x86_64-linux-gnu"),
            commit_lock_key: "linux_ghostty_commit",
            archive_lock_key: "linux_x86_64_archive_sha256",
            metadata_digest_key: "vt_archive_sha256",
            archive: "libghostty-vt.a",
            link_name: "ghostty-vt",
            system_libraries: &[],
        },
        "aarch64-apple-ios" => TargetArtifact {
            platform_ref: "MacOSGhostty.ref",
            provenance: "Vendor/libghostty-ios-arm64.version",
            library_dir: "Vendor/GhosttyKit.xcframework/ios-arm64",
            zig_target: ZigTarget::NativeBuild {
                key: "GHOSTTY_BUILD_IOS_TARGET",
                suffix: "",
            },
            commit_lock_key: "macos_ghostty_commit",
            archive_lock_key: "ios_arm64_archive_sha256",
            metadata_digest_key: "combined_archive_sha256",
            archive: "libghostty.a",
            link_name: "ghostty",
            system_libraries: &["c++"],
        },
        "aarch64-apple-ios-sim" => TargetArtifact {
            platform_ref: "MacOSGhostty.ref",
            provenance: "Vendor/libghostty-ios-arm64-simulator.version",
            library_dir: "Vendor/GhosttyKit.xcframework/ios-arm64-simulator",
            zig_target: ZigTarget::NativeBuild {
                key: "GHOSTTY_BUILD_IOS_TARGET",
                suffix: "-simulator",
            },
            commit_lock_key: "macos_ghostty_commit",
            archive_lock_key: "ios_arm64_simulator_archive_sha256",
            metadata_digest_key: "combined_archive_sha256",
            archive: "libghostty.a",
            link_name: "ghostty",
            system_libraries: &["c++"],
        },
        "aarch64-linux-android" => TargetArtifact {
            platform_ref: "AndroidGhostty.ref",
            provenance: "Vendor/GhosttyVt/android-arm64.version",
            library_dir: "Vendor/GhosttyVt/android-arm64/lib",
            zig_target: ZigTarget::Fixed("aarch64-linux-android.29"),
            commit_lock_key: "android_ghostty_commit",
            archive_lock_key: "android_arm64_archive_sha256",
            metadata_digest_key: "vt_archive_sha256",
            archive: "libghostty-vt.a",
            link_name: "ghostty-vt",
            system_libraries: &[],
        },
        "x86_64-pc-windows-msvc" => windows_artifact("x86_64", "windows-x86_64"),
        "aarch64-pc-windows-msvc" => windows_artifact("aarch64", "windows-arm64"),
        _ => panic!("Kodosi's vendored libghostty-vt artifact does not support {target}"),
    }
}

fn windows_artifact(arch: &'static str, layout: &'static str) -> TargetArtifact {
    let (provenance, library_dir, zig_target, archive_lock_key) = match layout {
        "windows-x86_64" => (
            "Vendor/GhosttyVt/windows-x86_64.version",
            "Vendor/GhosttyVt/windows-x86_64/lib",
            "x86_64-windows-msvc",
            "windows_x86_64_archive_sha256",
        ),
        _ => (
            "Vendor/GhosttyVt/windows-arm64.version",
            "Vendor/GhosttyVt/windows-arm64/lib",
            "aarch64-windows-msvc",
            "windows_arm64_archive_sha256",
        ),
    };
    debug_assert!(zig_target.starts_with(arch));
    TargetArtifact {
        platform_ref: "WindowsGhostty.ref",
        provenance,
        library_dir,
        zig_target: ZigTarget::Fixed(zig_target),
        commit_lock_key: "windows_ghostty_commit",
        archive_lock_key,
        metadata_digest_key: "vt_archive_sha256",
        archive: "ghostty-vt-static.lib",
        link_name: "ghostty-vt-static",
        system_libraries: &["ntdll"],
    }
}

fn default_ghostty_dir() -> PathBuf {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for _ in 0..3 {
        root.pop();
    }
    root.join("third_party/ghostty")
}

fn lock_value(key: &str) -> &'static str {
    GHOSTTY_LOCK
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .unwrap_or_else(|| panic!("Ghostty.lock must contain {key}"))
}

fn metadata_value<'a>(metadata: &'a str, key: &str, source: &Path) -> &'a str {
    metadata
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .unwrap_or_else(|| panic!("{} must contain {key}", source.display()))
}

fn require_platform_ref(path: &Path, expected: &str, lock_key: &str) {
    let value = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
    assert_eq!(
        value,
        format!("{expected}\n"),
        "{} must exactly match {lock_key} in Ghostty.lock",
        path.display()
    );
}

fn sha256_file(path: &Path) -> String {
    let mut file = fs::File::open(path)
        .unwrap_or_else(|error| panic!("failed to open {}: {error}", path.display()));
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 8 * 1024];
    loop {
        let count = file
            .read(&mut buffer)
            .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    let digest = hasher.finalize();
    digest.iter().fold(
        String::with_capacity(digest.len() * 2),
        |mut output, byte| {
            write!(output, "{byte:02x}").expect("writing to String cannot fail");
            output
        },
    )
}

fn require_metadata(metadata: &str, key: &str, expected: &str, source: &Path) {
    let actual = metadata
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")));
    assert_eq!(
        actual,
        Some(expected),
        "{} must contain {key}={expected}",
        source.display()
    );
}
