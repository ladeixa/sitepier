use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;

use base64::Engine;
use tempfile::tempdir;

use sitepier::app::SitePierApp;
use sitepier::browser::{AppModeCapability, BrowserInstallation, BrowserKind, DetectedBrowser};
use sitepier::catalog::{CatalogEntry, CatalogOrigin};
use sitepier::config::IconConfig;
use sitepier::errors::SitePierError;
use sitepier::installer::icons::{
    classify_icon_source, convert_svg_to_png, icon_source_from_user_input, inspect_icon_input,
    normalize_svg_current_color, prepare_app_icon, ResolvedIconInput, DEFAULT_SVG_CURRENT_COLOR,
};
use sitepier::installer::{IconOrigin, InstallOptions};
use sitepier::utils::validation::{is_valid_png_bytes, validate_svg_bytes};
use sitepier::utils::xdg::XdgPaths;

const SAMPLE_CURRENT_COLOR_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M9.205 8.658v-2.26c0-.19.072-.333.238-.428l4.543-2.616 4.543 2.616v5.232l-4.543 2.616-4.543-2.616z"/></svg>"#;

const MULTILINE_XML_SVG: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<!-- Custom multiline SVG with metadata, transforms, and explicit hex colors -->
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64">
  <title>Custom Test App</title>
  <metadata>SitePier test asset</metadata>
  <g transform="translate(4, 4)">
    <rect x="0" y="0" width="56" height="56" rx="12" fill="#2E7D32"/>
    <circle cx="28" cy="28" r="14" fill="rgb(255, 255, 255)"/>
  </g>
</svg>"##;

fn mock_chrome() -> DetectedBrowser {
    DetectedBrowser {
        kind: BrowserKind::GoogleChrome,
        installation: BrowserInstallation::NativeBinary(PathBuf::from(
            "/usr/bin/google-chrome-stable",
        )),
        capability: AppModeCapability::ChromiumAppMode,
        notes: None,
    }
}

fn make_valid_png_bytes() -> Vec<u8> {
    let (png, _) = convert_svg_to_png(MULTILINE_XML_SVG.as_bytes(), 64, "auto").unwrap();
    png
}

fn count_visible_nonblack_pixels(png_bytes: &[u8]) -> usize {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).unwrap();
    let data = &buf[..info.buffer_size()];
    let mut count = 0usize;
    for px in data.chunks_exact(4) {
        let (r, g, b, a) = (px[0], px[1], px[2], px[3]);
        if a > 32 && (r > 32 || g > 32 || b > 32) {
            count += 1;
        }
    }
    count
}

#[test]
fn inline_svg_current_color_and_multiline_xml_install_as_real_app_icons() {
    // 1. Verify currentColor normalization injects predictable visible color and renders visible pixels.
    let normalized = normalize_svg_current_color(SAMPLE_CURRENT_COLOR_SVG.as_bytes());
    let norm_str = std::str::from_utf8(&normalized).unwrap();
    assert!(norm_str.contains(DEFAULT_SVG_CURRENT_COLOR));

    let (png_bytes, _) =
        convert_svg_to_png(SAMPLE_CURRENT_COLOR_SVG.as_bytes(), 128, "auto").unwrap();
    assert!(is_valid_png_bytes(&png_bytes));
    assert!(
        count_visible_nonblack_pixels(&png_bytes) > 50,
        "currentColor SVG must render clearly visible non-transparent, non-black pixels"
    );

    // 2. Verify inline SVG (including multiline XML declaration) installs end-to-end as a managed app icon.
    let tmp = tempdir().unwrap();
    let xdg = XdgPaths::from_roots(
        tmp.path().join("cfg"),
        tmp.path().join("data"),
        tmp.path().join("cache"),
    );
    let mut app = SitePierApp::with_xdg(xdg.clone(), vec![mock_chrome()]).unwrap();

    for (id, name, url, svg_src) in [
        (
            "inline-current",
            "Inline CurrentColor",
            "https://inline1.example.com",
            SAMPLE_CURRENT_COLOR_SVG,
        ),
        (
            "inline-multiline",
            "Inline Multiline",
            "https://inline2.example.com",
            MULTILINE_XML_SVG,
        ),
    ] {
        let icon_src = icon_source_from_user_input(svg_src, None).unwrap();
        assert!(icon_src.inline_source.is_some());
        assert!(icon_src.local_path.is_none());

        let preview = inspect_icon_input(svg_src).unwrap().unwrap();
        assert!(!preview.preview_rows.is_empty());

        let entry = CatalogEntry {
            id: id.to_string(),
            name: name.to_string(),
            url: url.to_string(),
            description: "Inline SVG icon test".to_string(),
            aliases: vec![],
            keywords: vec![],
            icon: icon_src,
            categories: vec!["Utility".to_string()],
            preferred_browser: None,
            origin: CatalogOrigin::Custom,
        };
        app.add_custom_app(entry, vec![]).unwrap();
        let rep = app
            .install_by_id(
                id,
                &InstallOptions {
                    offline: true,
                    ..InstallOptions::default()
                },
            )
            .unwrap();

        assert_eq!(rep.app.icon_origin, IconOrigin::UserInline);
        assert!(rep.app.icon_png_path.is_file());
        assert!(rep.app.icon_svg_path.as_ref().unwrap().is_file());
        let installed_png = fs::read(&rep.app.icon_png_path).unwrap();
        assert!(is_valid_png_bytes(&installed_png));
        assert!(count_visible_nonblack_pixels(&installed_png) > 100);
        assert!(xdg.hicolor_icon_path(id, 256).is_file());
        assert!(xdg.hicolor_svg_path(id).is_file());
    }
}

#[test]
fn percent_encoded_and_base64_svg_and_png_data_uris_install_cleanly() {
    let pct_encoded = format!(
        "data:image/svg+xml;charset=utf-8,{}",
        percent_encoding::utf8_percent_encode(
            SAMPLE_CURRENT_COLOR_SVG,
            percent_encoding::NON_ALPHANUMERIC
        )
    );
    let b64_svg = format!(
        "data:image/svg+xml;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(MULTILINE_XML_SVG.as_bytes())
    );
    let sample_png = make_valid_png_bytes();
    let b64_png = format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&sample_png)
    );

    assert!(matches!(
        classify_icon_source(&pct_encoded).unwrap(),
        ResolvedIconInput::SvgDataUri { .. }
    ));
    assert!(matches!(
        classify_icon_source(&b64_svg).unwrap(),
        ResolvedIconInput::SvgDataUri { .. }
    ));
    assert!(matches!(
        classify_icon_source(&b64_png).unwrap(),
        ResolvedIconInput::RasterDataUri { .. }
    ));

    let tmp = tempdir().unwrap();
    let xdg = XdgPaths::from_roots(
        tmp.path().join("cfg"),
        tmp.path().join("data"),
        tmp.path().join("cache"),
    );
    let mut app = SitePierApp::with_xdg(xdg, vec![mock_chrome()]).unwrap();

    for (id, name, url, uri) in [
        (
            "uri-pct",
            "URI Percent",
            "https://pct.example.com",
            &pct_encoded,
        ),
        ("uri-b64", "URI Base64", "https://b64.example.com", &b64_svg),
        ("uri-png", "URI PNG", "https://png.example.com", &b64_png),
    ] {
        let icon = icon_source_from_user_input(uri, None).unwrap();
        let entry = CatalogEntry {
            id: id.to_string(),
            name: name.to_string(),
            url: url.to_string(),
            description: "Data URI icon test".to_string(),
            aliases: vec![],
            keywords: vec![],
            icon,
            categories: vec!["Utility".to_string()],
            preferred_browser: None,
            origin: CatalogOrigin::Custom,
        };
        app.add_custom_app(entry, vec![]).unwrap();
        let rep = app
            .install_by_id(
                id,
                &InstallOptions {
                    offline: true,
                    ..InstallOptions::default()
                },
            )
            .unwrap();
        assert_eq!(rep.app.icon_origin, IconOrigin::UserInline);
        let bytes = fs::read(&rep.app.icon_png_path).unwrap();
        assert!(is_valid_png_bytes(&bytes));
        assert!(count_visible_nonblack_pixels(&bytes) > 50);
    }
}

#[test]
fn local_svg_and_png_files_load_and_missing_file_gives_clear_error() {
    let tmp = tempdir().unwrap();
    let svg_file = tmp.path().join("local.svg");
    let png_file = tmp.path().join("local.png");
    let bad_file = tmp.path().join("unsupported.txt");

    fs::write(&svg_file, MULTILINE_XML_SVG).unwrap();
    fs::write(&png_file, make_valid_png_bytes()).unwrap();
    fs::write(&bad_file, "just plain text, not an image").unwrap();

    let src_svg = icon_source_from_user_input(svg_file.to_str().unwrap(), None).unwrap();
    assert!(src_svg.local_path.is_some());

    let src_png = icon_source_from_user_input(png_file.to_str().unwrap(), None).unwrap();
    assert!(src_png.local_path.is_some());

    // Unsupported file format gives UnsupportedImageFormat.
    let err_fmt = icon_source_from_user_input(bad_file.to_str().unwrap(), None).unwrap_err();
    assert!(matches!(err_fmt, SitePierError::UnsupportedImageFormat(_)));

    // Nonexistent local file gives clear IconFileError (not raw generic IO).
    let missing = tmp.path().join("does-not-exist.svg");
    let err_missing = icon_source_from_user_input(missing.to_str().unwrap(), None).unwrap_err();
    assert!(matches!(err_missing, SitePierError::IconFileError { .. }));

    // Empty input resolves cleanly to Empty.
    assert_eq!(
        classify_icon_source("   ").unwrap(),
        ResolvedIconInput::Empty
    );
}

#[test]
fn rejects_malformed_oversized_and_malicious_svgs_and_data_uris() {
    // Malformed SVG
    assert!(matches!(
        classify_icon_source("<svg><path d=\"M0 0\"").unwrap_err(),
        SitePierError::InvalidSvg(_)
    ));
    // Non-SVG HTML markup must NOT hit filesystem
    assert!(matches!(
        classify_icon_source("<html><body>not svg</body></html>").unwrap_err(),
        SitePierError::InvalidSvg(_)
    ));

    // Malformed data URIs
    assert!(matches!(
        classify_icon_source("data:image/svg+xml").unwrap_err(),
        SitePierError::InvalidDataUri(_)
    ));
    assert!(matches!(
        classify_icon_source("data:image/svg+xml;base64,!!!not-base64!!!").unwrap_err(),
        SitePierError::InvalidDataUri(_)
    ));
    assert!(matches!(
        classify_icon_source("data:text/html;base64,PGh0bWw+PC9odG1sPg==").unwrap_err(),
        SitePierError::UnsupportedImageFormat(_)
    ));

    // Malicious SVGs
    let hostile_cases = [
        r#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#,
        r#"<svg xmlns="http://www.w3.org/2000/svg" onfocus="evil()"><rect width="10" height="10"/></svg>"#,
        r#"<svg xmlns="http://www.w3.org/2000/svg"><foreignObject><body>x</body></foreignObject></svg>"#,
        r#"<!DOCTYPE svg [<!ENTITY xxe SYSTEM "file:///etc/passwd">]><svg>&xxe;</svg>"#,
        r#"<svg xmlns="http://www.w3.org/2000/svg"><image href="file:///etc/passwd" width="10" height="10"/></svg>"#,
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><use xlink:href="https://evil.test/x.svg#a"/></svg>"#,
        r#"<svg xmlns="http://www.w3.org/2000/svg"><rect style="fill:url(https://evil.test/x.png)" width="10" height="10"/></svg>"#,
    ];
    for svg in hostile_cases {
        assert!(
            validate_svg_bytes(svg.as_bytes()).is_err(),
            "hostile SVG must be rejected: {svg}"
        );
    }

    // Oversized SVG (> 2 MiB)
    let mut big = String::from("<svg xmlns=\"http://www.w3.org/2000/svg\">");
    big.push_str(&"a".repeat(2 * 1024 * 1024 + 64));
    big.push_str("</svg>");
    assert!(matches!(
        validate_svg_bytes(big.as_bytes()).unwrap_err(),
        SitePierError::InvalidSvg(_)
    ));
}

#[test]
fn mock_http_server_handles_svg_png_redirect_404_and_invalid_html() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let sample_png = make_valid_png_bytes();
    let png_for_server = sample_png.clone();

    let handle = thread::spawn(move || {
        // Serve 5 sequential requests from this test.
        for _ in 0..5 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut req_buf = [0u8; 2048];
            let n = stream.read(&mut req_buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&req_buf[..n]);
            let path = req
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("/");

            match path {
                "/icon-svg" => {
                    let body = SAMPLE_CURRENT_COLOR_SVG.as_bytes();
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: image/svg+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(body);
                }
                "/redirect-to-png" => {
                    let hdr = format!(
                        "HTTP/1.1 302 Found\r\nLocation: http://{addr}/actual.png\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                }
                "/actual.png" => {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        png_for_server.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(&png_for_server);
                }
                "/not-found" => {
                    let _ = stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: 9\r\nConnection: close\r\n\r\nNot Found",
                    );
                }
                _ => {
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 19\r\nConnection: close\r\n\r\n<html>error</html>",
                    );
                }
            }
        }
    });

    let tmp = tempdir().unwrap();
    let xdg = XdgPaths::from_roots(
        tmp.path().join("cfg"),
        tmp.path().join("data"),
        tmp.path().join("cache"),
    );
    let cfg = IconConfig {
        allow_generated_fallback: false,
        download_timeout_secs: 5,
        ..Default::default()
    };

    // 1. Extensionless SVG URL detected via Content-Type & SVG root.
    let svg_src = icon_source_from_user_input(&format!("http://{addr}/icon-svg"), None).unwrap();
    let prep1 = prepare_app_icon(
        "http-svg",
        "HTTP SVG",
        &svg_src,
        &xdg.icon_cache_dir(),
        &xdg.app_dir("http-svg"),
        &xdg.icons_hicolor_dir,
        &cfg,
        true,
        false,
    )
    .unwrap();
    assert_eq!(prep1.origin, IconOrigin::OfficialRemote);
    assert!(is_valid_png_bytes(&fs::read(&prep1.primary_png).unwrap()));

    // 2. 302 Redirect -> PNG (consumes 2 requests on server).
    let redir_src =
        icon_source_from_user_input(&format!("http://{addr}/redirect-to-png"), None).unwrap();
    let prep2 = prepare_app_icon(
        "http-png",
        "HTTP PNG",
        &redir_src,
        &xdg.icon_cache_dir(),
        &xdg.app_dir("http-png"),
        &xdg.icons_hicolor_dir,
        &cfg,
        true,
        false,
    )
    .unwrap();
    assert_eq!(prep2.origin, IconOrigin::OfficialRemote);
    assert!(is_valid_png_bytes(&fs::read(&prep2.primary_png).unwrap()));

    // 3. 404 returns IconDownloadFailed (and does NOT overwrite an existing valid icon!).
    let existing_png_before = fs::read(&prep2.primary_png).unwrap();
    let err404_src =
        icon_source_from_user_input(&format!("http://{addr}/not-found"), None).unwrap();
    let err404 = prepare_app_icon(
        "http-png",
        "HTTP PNG",
        &err404_src,
        &xdg.icon_cache_dir(),
        &xdg.app_dir("http-png"),
        &xdg.icons_hicolor_dir,
        &cfg,
        true,
        false,
    )
    .unwrap_err();
    assert!(matches!(err404, SitePierError::IconDownloadFailed { .. }));
    assert_eq!(
        fs::read(&prep2.primary_png).unwrap(),
        existing_png_before,
        "failed icon download must never overwrite an existing valid icon"
    );

    // 4. HTML returned from image URL fails cleanly rather than corrupting icon.
    let html_src = icon_source_from_user_input(&format!("http://{addr}/html-page"), None).unwrap();
    let err_html = prepare_app_icon(
        "http-html",
        "HTTP HTML",
        &html_src,
        &xdg.icon_cache_dir(),
        &xdg.app_dir("http-html"),
        &xdg.icons_hicolor_dir,
        &cfg,
        true,
        false,
    )
    .unwrap_err();
    assert!(matches!(err_html, SitePierError::IconDownloadFailed { .. }));

    let _ = handle.join();
}
