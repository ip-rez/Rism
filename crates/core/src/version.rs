//! The version mapping — the ONE documented place.
//!
//! Machine-read forms are SemVer (Cargo, npm, Tauri configs, tags): `1.4.0-beta.1`.
//! The display form (Android `versionName`, Settings, README) drops the patch-zero of a
//! beta and, for the first beta only, the implicit counter: `1.4.0-beta.1` → `1.4-beta`;
//! `1.4.0-beta.2` → `1.4-beta.2`. A final is shown as written: `1.0.0` → `1.0.0`.

/// The SemVer this build was compiled from (`rism-core`'s crate version).
pub const SEMVER: &str = env!("CARGO_PKG_VERSION");

/// The display form of [`SEMVER`]: `1.4.0-beta.1` → `1.4-beta`, `1.4.0-beta.2` → `1.4-beta.2`,
/// `1.0.0` → `1.0.0`, `1.2.3` → `1.2.3`.
pub fn display(semver: &str) -> String {
    let (core, pre) = match semver.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (semver, None),
    };
    let numbers: Vec<&str> = core.split('.').collect();
    let mut out = String::from(numbers[0]);
    if let Some(second) = numbers.get(1) {
        out.push('.');
        out.push_str(second);
    }
    // A beta drops its trailing zero patch (`1.4.0-beta.1` → `1.4-beta`); a final keeps it
    // (`1.0.0` → `1.0.0`): the stable version is named with all three numbers.
        match numbers.get(2) {
            Some(&patch) if patch != "0" => {
                out.push('.');
                out.push_str(patch);
            }
            Some(_) if pre.is_none() => out.push_str(".0"),
            _ => {}
        }
    if let Some(pre) = pre {
        // `beta.1` on a `0.1.0` core is the first beta: the counter is implicit in the
        // display form. Any other pre-release shows as written.
        let first_beta = numbers.get(2).map(|p| *p == "0").unwrap_or(false) && pre == "beta.1";
        out.push('-');
        out.push_str(if first_beta { "beta" } else { pre });
    }
    out
}

/// The display form of this build.
pub fn current_display() -> String {
    display(SEMVER)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_forms_map_one_way() {
        assert_eq!(display("0.1.0-beta.1"), "0.1-beta");
        assert_eq!(display("0.1.0-beta.2"), "0.1-beta.2");
        // A final is shown as written, patch-zero included (1.0.0 stable).
        assert_eq!(display("1.0.0"), "1.0.0");
        assert_eq!(display("1.2.3"), "1.2.3");
        assert_eq!(display("0.2.0-beta.1"), "0.2-beta");
        assert_eq!(display("0.4.0-beta.1"), "0.4-beta");
        assert_eq!(display("0.5.0-beta.1"), "0.5-beta");
        assert_eq!(display("0.6.0-beta.1"), "0.6-beta");
        assert_eq!(display("1.2.0-beta.1"), "1.2-beta");
        assert_eq!(display("1.3.0-beta.1"), "1.3-beta");
        assert_eq!(display("1.4.0-beta.1"), "1.4-beta");
    }

    #[test]
    fn the_build_is_1_0_0() {
        // 1.0.0: the version lives in ONE place (the workspace package version) and reaches
        // every other file from there; a stale one is a release with the wrong name.
        assert_eq!(SEMVER, "1.0.0");
        assert_eq!(current_display(), "1.0.0");
    }
}
