//! Property tests: saved settings load back unchanged, and loading arbitrary bytes never panics.

use std::fs;

use std::collections::BTreeMap;

use phpr_settings::{
    LayoutState, LoadNotice, Settings, SettingsStore, ToolWindowState, WindowState,
};
use proptest::prelude::*;

fn window() -> impl Strategy<Value = WindowState> {
    (
        -5000.0f32..5000.0,
        -5000.0f32..5000.0,
        400.0f32..5000.0,
        300.0f32..5000.0,
        any::<bool>(),
    )
        .prop_map(|(x, y, width, height, maximized)| WindowState {
            x,
            y,
            width,
            height,
            maximized,
        })
}

fn tool_windows() -> impl Strategy<Value = BTreeMap<String, ToolWindowState>> {
    prop::collection::btree_map(
        "[A-Za-z]{1,12}",
        (any::<bool>(), proptest::option::of(50.0f32..2000.0))
            .prop_map(|(visible, size)| ToolWindowState { visible, size }),
        0..8,
    )
}

fn settings() -> impl Strategy<Value = Settings> {
    (
        proptest::option::of("[a-z]{1,10}"),
        proptest::option::of(window()),
        (tool_windows(), any::<bool>()),
        prop::collection::vec(("[ -~]{1,40}", any::<u32>()), 0..20),
    )
        .prop_map(|(theme, window, (tool_windows, status_bar), recent)| {
            let mut settings = Settings {
                theme,
                window,
                layout: LayoutState {
                    tool_windows,
                    status_bar,
                },
                ..Settings::default()
            };
            for (path, time) in recent {
                settings.add_recent_project(&path, u64::from(time));
            }
            settings
        })
}

fn temp_file(tag: &str, case: u64) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "phpr-settings-prop-{tag}-{}-{case}",
        std::process::id()
    ))
}

proptest! {
    #[test]
    fn save_then_load_is_identity(settings in settings(), case in any::<u64>()) {
        let dir = temp_file("roundtrip", case);
        let store = SettingsStore::new(dir.join("settings.json"));
        store.save(&settings).expect("save");
        let outcome = store.load();
        let _ = fs::remove_dir_all(&dir);
        prop_assert_eq!(outcome.notice, LoadNotice::Loaded);
        prop_assert_eq!(outcome.settings, settings);
    }

    #[test]
    fn loading_arbitrary_bytes_never_panics(bytes in prop::collection::vec(any::<u8>(), 0..200), case in any::<u64>()) {
        let dir = temp_file("garbage", case);
        fs::create_dir_all(&dir).expect("mkdir");
        let store = SettingsStore::new(dir.join("settings.json"));
        fs::write(store.path(), &bytes).expect("write");
        let outcome = store.load();
        let _ = fs::remove_dir_all(&dir);
        // Whatever was in the file, the result is usable settings.
        prop_assert!(outcome.settings.window.is_none_or(|w| w.is_sane()));
    }
}
