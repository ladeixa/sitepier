use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

use tempfile::tempdir;

use sitepier::browser::detect::find_in_path;
use sitepier::installer::self_desktop::{
    build_self_launch_command, detect_terminal_in_dirs, inspect_self_desktop,
    install_self_desktop_with_terminal, remove_self_desktop, render_self_desktop_entry,
    verify_self_desktop_ownership, DetectedTerminal, TerminalKind, SITEPIER_DESKTOP_FILENAME,
    SITEPIER_SELF_MANAGED_KEY, SITEPIER_WM_CLASS,
};
use sitepier::utils::validation::is_valid_png_bytes;
use sitepier::utils::xdg::XdgPaths;

#[test]
fn kitty_launch_command_uses_dedicated_sitepier_class_without_single_instance() {
    let kitty = DetectedTerminal {
        kind: TerminalKind::Kitty,
        binary: PathBuf::from("/usr/bin/kitty"),
    };
    let cmd = build_self_launch_command(
        &kitty,
        PathBuf::from("/home/user/.local/bin/sitepier").as_path(),
    );

    assert_eq!(cmd.program, "/usr/bin/kitty");
    assert_eq!(
        cmd.args,
        vec![
            "--class=sitepier",
            "--title=SitePier",
            "--",
            "/home/user/.local/bin/sitepier",
        ]
    );
    assert!(
        !cmd.args
            .iter()
            .any(|a| a == "-1" || a == "--single-instance"),
        "must not pass --single-instance so normal Kitty windows stay unaffected"
    );
}

#[test]
fn terminal_detection_prefers_kitty_and_supports_cross_distro_fallbacks() {
    let tmp = tempdir().unwrap();
    let bin_dir = tmp.path().join("bin");
    fs::create_dir_all(&bin_dir).unwrap();

    // Foot only
    let foot = bin_dir.join("foot");
    fs::write(&foot, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&foot, fs::Permissions::from_mode(0o755)).unwrap();

    let det1 = detect_terminal_in_dirs(std::slice::from_ref(&bin_dir), None).unwrap();
    assert_eq!(det1.kind, TerminalKind::Foot);
    let foot_cmd =
        build_self_launch_command(&det1, PathBuf::from("/usr/local/bin/sitepier").as_path());
    assert!(foot_cmd.args.contains(&"--app-id=sitepier".to_string()));

    // Once kitty is also present, kitty is preferred by default.
    let kitty = bin_dir.join("kitty");
    fs::write(&kitty, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&kitty, fs::Permissions::from_mode(0o755)).unwrap();

    let det2 = detect_terminal_in_dirs(std::slice::from_ref(&bin_dir), None).unwrap();
    assert_eq!(det2.kind, TerminalKind::Kitty);

    // Explicit override still selects foot.
    let det3 = detect_terminal_in_dirs(std::slice::from_ref(&bin_dir), Some("foot")).unwrap();
    assert_eq!(det3.kind, TerminalKind::Foot);
}

#[test]
fn self_desktop_install_validates_and_removes_safely() {
    let tmp = tempdir().unwrap();
    let xdg = XdgPaths::from_roots(
        tmp.path().join("cfg"),
        tmp.path().join("data"),
        tmp.path().join("cache"),
    );
    xdg.ensure_dirs().unwrap();

    // Place an unrelated desktop entry and a SitePier-managed web app entry that must survive self-removal.
    let unrelated = xdg.applications_dir.join("kitty.desktop");
    fs::write(&unrelated, "[Desktop Entry]\nName=Kitty\n").unwrap();
    let webapp = xdg.applications_dir.join("sitepier-youtube.desktop");
    fs::write(
        &webapp,
        "[Desktop Entry]\nName=YouTube\nX-SitePier-Managed=true\n",
    )
    .unwrap();

    let kitty = DetectedTerminal {
        kind: TerminalKind::Kitty,
        binary: PathBuf::from("/usr/bin/kitty"),
    };
    let report = install_self_desktop_with_terminal(
        &xdg,
        PathBuf::from("/home/user/.local/bin/sitepier").as_path(),
        &kitty,
        "auto",
    )
    .unwrap();

    assert_eq!(report.wm_class, SITEPIER_WM_CLASS);
    assert_eq!(
        report.desktop_file.file_name().and_then(|s| s.to_str()),
        Some(SITEPIER_DESKTOP_FILENAME)
    );
    assert!(report.desktop_file.exists());
    assert!(report.icon_svg.exists());
    assert!(report.icon_png.exists());
    assert!(is_valid_png_bytes(&fs::read(&report.icon_png).unwrap()));
    assert_eq!(report.hicolor_files.len(), 4); // scalable SVG + 64, 128, 256 PNG

    let raw = fs::read_to_string(&report.desktop_file).unwrap();
    assert!(raw.contains("Name=SitePier"));
    assert!(raw.contains("Terminal=false"));
    assert!(raw.contains("StartupWMClass=sitepier"));
    assert!(raw.contains("--class=sitepier"));
    assert!(raw.contains(SITEPIER_SELF_MANAGED_KEY));
    verify_self_desktop_ownership(&report.desktop_file).unwrap();

    if let Some(validator) = find_in_path("desktop-file-validate") {
        let out = Command::new(validator)
            .arg(&report.desktop_file)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "desktop-file-validate failed for sitepier.desktop:\nstdout: {}\nstderr: {}\ncontent:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
            raw
        );
    }

    let status = inspect_self_desktop(&xdg);
    assert!(status.installed);
    assert!(status.icon_png_present);
    assert_eq!(status.wm_class.as_deref(), Some("sitepier"));

    // Safe removal cleans SitePier's own desktop file and self icons while leaving kitty.desktop and managed web apps untouched.
    assert!(remove_self_desktop(&xdg).unwrap());
    assert!(!report.desktop_file.exists());
    assert!(!report.icon_png.exists());
    assert!(
        unrelated.exists(),
        "unrelated kitty.desktop must remain untouched"
    );
    assert!(
        webapp.exists(),
        "managed web app desktop entry must remain untouched"
    );
}

#[test]
fn self_desktop_ownership_rejects_unowned_desktop_file() {
    let tmp = tempdir().unwrap();
    let forged = tmp.path().join("sitepier.desktop");
    fs::write(&forged, "[Desktop Entry]\nName=Custom\n").unwrap();
    assert!(verify_self_desktop_ownership(&forged).is_err());

    // Also verify Exec quoting with spaces in binary path.
    let kitty = DetectedTerminal {
        kind: TerminalKind::Kitty,
        binary: PathBuf::from("/usr/bin/kitty"),
    };
    let cmd = build_self_launch_command(&kitty, PathBuf::from("/opt/my apps/sitepier").as_path());
    let rendered =
        render_self_desktop_entry(&cmd, PathBuf::from("/tmp/sitepier.png").as_path()).unwrap();
    assert!(rendered.contains("\"/opt/my apps/sitepier\""));
}
