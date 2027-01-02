//! Real-browser integration coverage for the persistent Chrome executor.

use std::path::PathBuf;

use renderweave_chrome::{ChromeOptions, ChromeRenderer};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web/chrome-backend-seek.html")
}

#[test]
#[ignore = "requires a locally installed Chrome 159 or compatible Chromium"]
fn persistent_page_seeks_waits_for_page_work_and_preserves_diagnostics() {
    let mut renderer = ChromeRenderer::open(&fixture(), 32, 24, &ChromeOptions::default())
        .expect("installed Chrome should launch");
    let green = renderer.capture_at_time(0.25).unwrap();
    assert_eq!((green.width(), green.height()), (32, 24));
    assert_eq!(green.rgba().len(), 32 * 24 * 4);
    assert_eq!(green.rgba()[..4], [34, 197, 94, 255]);
    assert!(green.png().starts_with(b"\x89PNG\r\n\x1a\n"));

    let blue = renderer.capture_at_time(0.75).unwrap();
    assert_eq!(blue.rgba()[..4], [37, 99, 235, 255]);
    assert_ne!(green.rgba(), blue.rgba());

    let green_again = renderer.capture_at_time(0.25).unwrap();
    assert_eq!(green.rgba(), green_again.rgba());
    assert!(
        renderer
            .diagnostics()
            .iter()
            .any(|message| message.contains("chrome-backend-probe")),
        "page warning was not retained: {:?}",
        renderer.diagnostics()
    );
}
