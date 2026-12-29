use std::fs;
use std::path::PathBuf;
use std::process::Command;

use tempfile::tempdir;

use sitepier::browser::detect::find_in_path;
use sitepier::browser::launch::{build_launch_command, LaunchCommand};
use sitepier::browser::{AppModeCapability, BrowserInstallation, BrowserKind, DetectedBrowser};
use sitepier::installer::desktop::{
    escape_exec_arg, render_desktop_entry, verify_sitepier_desktop_ownership, DesktopEntrySpec,
    SITEPIER_MANAGED_KEY,
};

#[test]
fn desktop_entry_escaping_and_exec_quoting() {
    assert_eq!(
        escape_exec_arg("--app=https://example.com/a?x=1&y=2"),
        "\"--app=https://example.com/a?x=1&y=2\""
    );
    // Percent signs must be doubled to avoid field-code expansion.
    assert_eq!(
        escape_exec_arg("https://example.com/hello%20world"),
        "https://example.com/hello%%20world"
    );
    // Paths with spaces and dollar signs must be quoted and escaped.
    assert_eq!(
        escape_exec_arg("/opt/my $browser/bin"),
        "\"/opt/my \\\\$browser/bin\""
    );
}

#[test]
fn generated_desktop_entry_passes_freedesktop_validation() {
    let browser = DetectedBrowser {
        kind: BrowserKind::Chromium,
        installation: BrowserInstallation::NativeBinary(PathBuf::from("/usr/bin/chromium")),
        capability: AppModeCapability::ChromiumAppMode,
        notes: None,
    };

    let exec = build_launch_command(
        &browser,
        "https://www.youtube.com/watch?v=abc&list=1%202",
        "sitepier-youtube",
        None,
    )
    .unwrap();

    let content = render_desktop_entry(&DesktopEntrySpec {
        app_id: "youtube".to_string(),
        name: "YouTube".to_string(),
        comment: "Watch videos on YouTube".to_string(),
        url: "https://www.youtube.com/watch?v=abc&list=1%202".to_string(),
        browser_id: "chromium".to_string(),
        exec,
        icon_path: "/tmp/sitepier-youtube.png".to_string(),
        categories: vec!["AudioVideo".to_string(), "Video".to_string()],
        wm_class: "chrome-www.youtube.com__watch-Default".to_string(),
        no_display_alias: false,
    })
    .unwrap();

    assert!(content.contains("[Desktop Entry]"));
    assert!(content.contains("Terminal=false"));
    assert!(content.contains("StartupWMClass=chrome-www.youtube.com__watch-Default"));
    assert!(content.contains(SITEPIER_MANAGED_KEY));
    assert!(content.contains("%%20"));

    // Write to temp file and validate with `desktop-file-validate` if available on host.
    let tmp = tempdir().unwrap();
    let desktop_path = tmp.path().join("sitepier-youtube.desktop");
    fs::write(&desktop_path, &content).unwrap();

    verify_sitepier_desktop_ownership(&desktop_path).unwrap();

    if let Some(validator) = find_in_path("desktop-file-validate") {
        let out = Command::new(validator).arg(&desktop_path).output().unwrap();
        assert!(
            out.status.success(),
            "desktop-file-validate failed:\nstdout: {}\nstderr: {}\ncontent:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
            content
        );
    }
}

#[test]
fn desktop_ownership_rejects_unrelated_files() {
    let tmp = tempdir().unwrap();

    // Unrelated filename
    let other = tmp.path().join("firefox.desktop");
    fs::write(&other, "[Desktop Entry]\nName=Firefox\n").unwrap();
    assert!(verify_sitepier_desktop_ownership(&other).is_err());

    // Matching prefix but missing SitePier marker
    let forged = tmp.path().join("sitepier-custom.desktop");
    fs::write(&forged, "[Desktop Entry]\nName=Custom\n").unwrap();
    assert!(verify_sitepier_desktop_ownership(&forged).is_err());

    // Valid Exec spec test
    let cmd = LaunchCommand {
        program: "/usr/bin/firefox".to_string(),
        args: vec![
            "--new-window".to_string(),
            "https://example.com".to_string(),
        ],
    };
    let rendered = render_desktop_entry(&DesktopEntrySpec {
        app_id: "example".to_string(),
        name: "Example".to_string(),
        comment: String::new(),
        url: "https://example.com".to_string(),
        browser_id: "firefox".to_string(),
        exec: cmd,
        icon_path: "/tmp/icon.png".to_string(),
        categories: vec!["Network".to_string()],
        wm_class: "sitepier-example".to_string(),
        no_display_alias: false,
    })
    .unwrap();
    assert!(rendered.contains("Exec=/usr/bin/firefox --new-window https://example.com"));
}
