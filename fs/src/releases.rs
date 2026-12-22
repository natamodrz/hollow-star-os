//! Versions of the system, and the list of releases on GitHub in which Update looks for a newer one.

/// A version such as `0.7.13`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// Finds `0.7.13` in text such as `Hollow Star OS v0.7.13 (Delta Kernel)`.
    pub fn find(text: &str) -> Option<Self> {
        let word = text
            .split_whitespace()
            .find(|w| w.trim_start_matches('v').contains('.'))?;
        let mut parts = word.trim_start_matches('v').split('.');
        let mut next = || parts.next()?.parse().ok();
        Some(Self(next()?, next()?, next()?))
    }
}

/// The newest release in the answer of `https://api.github.com/repos/<owner>/<name>/releases` that
/// has the files of an update (one of them is called `version`), and whether it is a test version.
/// Test versions count only with `tests`.
///
/// This is no reader of JSON: quotation marks inside of its texts have a `\` in front, so the names
/// of the fields with their quotation marks cannot be in the notes of a release.
pub fn newest(answer: &str, tests: bool) -> Option<(Version, bool)> {
    let mut found: Option<(Version, bool)> = None;
    for release in answer.split("\"tag_name\":").skip(1) {
        let tag = release.trim_start().strip_prefix('"')?.split('"').next()?;
        let field = |name: &str| {
            let (_, value) = release.split_once(name)?;
            Some(value.trim_start().starts_with("true"))
        };
        let Some(version) = Version::find(tag) else {
            continue;
        };
        let is_test = field("\"prerelease\":").unwrap_or(true);
        let is_draft = field("\"draft\":").unwrap_or(false);
        let is_complete = release
            .split("\"browser_download_url\":")
            .skip(1)
            .filter_map(|file| file.trim_start().strip_prefix('"')?.split('"').next())
            .any(|url| url.ends_with("/version"));
        if is_complete
            && !is_draft
            && (tests || !is_test)
            && found.is_none_or(|(best, _)| version > best)
        {
            found = Some((version, is_test));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, test: bool, files: &[&str], notes: &str) -> String {
        let files: Vec<String> = files
            .iter()
            .map(|f| {
                format!("{{\"name\":\"{f}\",\"browser_download_url\":\"https://x/{tag}/{f}\"}}")
            })
            .collect();
        format!(
            "{{\"url\":\"https://y\",\"tag_name\":\"{tag}\",\"draft\":false,\"prerelease\":{test},\
             \"assets\":[{}],\"body\":\"{notes}\"}}",
            files.join(",")
        )
    }

    #[test]
    fn finds_the_newest_with_files() {
        let all = [
            release("v0.7.140", true, &["os.iso"], ""),
            release(
                "v0.7.99",
                true,
                &["os.iso", "version"],
                "\\\"tag_name\\\":\\\"v9.9.9\\\"",
            ),
            release("v0.7.139", true, &["version", "sums"], ""),
            release("v0.7.100", false, &["version"], ""),
            release("other", false, &["version"], ""),
        ];
        let answer = format!("[{}]", all.join(","));
        assert_eq!(newest(&answer, true), Some((Version(0, 7, 139), true)));
        assert_eq!(newest(&answer, false), Some((Version(0, 7, 100), false)));
        // With spaces, as some servers write it.
        let spaced = answer.replace("\":", "\": ");
        assert_eq!(newest(&spaced, true), Some((Version(0, 7, 139), true)));
        assert_eq!(newest("[]", true), None);
        assert_eq!(newest("{\"message\":\"Not Found\"}", true), None);
        for end in 0..answer.len() {
            let _ = newest(&answer[..end], true);
        }
    }

    #[test]
    fn compares_versions() {
        let find = Version::find;
        assert_eq!(
            find("Hollow Star OS v0.7.13 (Delta Kernel)"),
            Some(Version(0, 7, 13))
        );
        assert!(find("0.7.100") > find("0.7.99"));
        assert_eq!(find("none"), None);
    }
}
