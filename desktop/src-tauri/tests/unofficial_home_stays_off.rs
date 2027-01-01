//! `unofficial-home` must never reach a released build: not through the default features, and not
//! through the release workflow (desktop/UNOFFICIAL-HOME.md).

const FEATURE: &str = "unofficial-home";

/// What `default` turns on, followed through other features, from the text of Cargo.toml.
fn default_turns_on(manifest: &str, wanted: &str) -> bool {
    let table = manifest.split("\n[features]").nth(1).unwrap_or("").split("\n[").next().unwrap_or("");
    let plain: String = table.lines().map(|l| l.split('#').next().unwrap_or("")).collect::<Vec<_>>().join("\n");
    let enables = |name: &str| -> Vec<String> {
        let mut rest = plain.as_str();
        while let Some(at) = rest.find('=') {
            let key = rest[..at].lines().last().unwrap_or("").trim().trim_matches('"');
            let list = rest[at + 1..].split(']').next().unwrap_or("");
            if key == name {
                return list.split('"').skip(1).step_by(2).map(str::to_string).collect();
            }
            rest = &rest[at + 1..];
        }
        Vec::new()
    };
    let (mut queue, mut seen) = (enables("default"), Vec::new());
    while let Some(next) = queue.pop() {
        if next == wanted {
            return true;
        }
        if !seen.contains(&next) {
            queue.extend(enables(&next));
            seen.push(next);
        }
    }
    false
}

/// A release step that could build with the feature.
fn release_turns_on(text: &str) -> bool {
    [FEATURE, "--all-features"].iter().any(|s| text.contains(s))
}

#[test]
fn the_feature_is_not_in_a_release() {
    assert!(!default_turns_on(include_str!("../Cargo.toml"), FEATURE), "{FEATURE} is on by default");
    assert!(!release_turns_on(include_str!("../../../.github/workflows/desktop-release.yml")), "the release workflow turns on {FEATURE}");
    assert!(!release_turns_on(include_str!("../tauri.conf.json")), "tauri.conf.json turns on {FEATURE}");
}

#[test]
fn the_check_can_fail() {
    assert!(default_turns_on("\n[features]\ndefault = [\"unofficial-home\"]\n", FEATURE));
    assert!(default_turns_on("\n[features]\ndefault = [\n  \"extra\",\n]\nextra = [\"unofficial-home\"]\n", FEATURE));
    assert!(!default_turns_on("\n[features]\ndefault = []\nunofficial-home = []\n", FEATURE));
    assert!(release_turns_on("run: cargo build --release --features unofficial-home"));
    assert!(release_turns_on("run: cargo build --all-features"));
}
