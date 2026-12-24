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

/// Milliseconds of an hour.
const HOUR: u64 = 3_600_000;
/// First check after logging in, when the network is probably there.
const FIRST: u64 = 30_000;
/// Next one when the computer is offline or the server did not answer.
const RETRY: u64 = 10 * 60_000;

/// When the background check for updates asks again, and what it has already told the user.
pub struct Schedule {
    /// Between two checks; 0: never.
    hours: u64,
    next: u64,
    last: u64,
    /// The next check does not wait for the time between two: it is the first, or one that failed.
    soon: bool,
    told: Option<Version>,
}

impl Schedule {
    pub fn new(now: u64) -> Self {
        Self {
            hours: 1,
            next: now + FIRST,
            last: now,
            soon: true,
            told: None,
        }
    }

    /// Uses the setting `update_check`: `1`, `2` or `4` hours, or `0`. Without one it is every hour.
    pub fn set(&mut self, setting: Option<&str>) {
        let hours = setting.and_then(|hours| hours.parse().ok()).unwrap_or(1);
        if hours == self.hours {
            return;
        }
        if !self.soon {
            self.next = self.last + hours * HOUR;
        }
        self.hours = hours;
    }

    /// Milliseconds until the next check, if there is one.
    pub fn wait(&self, now: u64) -> Option<u64> {
        (self.hours > 0).then(|| self.next.saturating_sub(now))
    }

    pub fn failed(&mut self, now: u64) {
        (self.last, self.next, self.soon) = (now, now + RETRY, true);
    }

    /// The network offers `version`. Returns whether to tell the user, which happens once for each
    /// version, and again after [`Self::later`].
    pub fn found(&mut self, now: u64, version: Version, current: Version) -> bool {
        (self.last, self.next, self.soon) = (now, now + self.hours * HOUR, false);
        let is_news = version > current && self.told != Some(version);
        if is_news {
            self.told = Some(version);
        }
        is_news
    }

    /// The user wants to hear of it again, after the time between two checks.
    pub fn later(&mut self, now: u64) {
        self.told = None;
        (self.last, self.next, self.soon) = (now, now + self.hours * HOUR, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_of_each_version_once_or_later_again() {
        let (old, new) = (Version(0, 7, 144), Version(0, 7, 145));
        let mut plan = Schedule::new(1000);
        assert_eq!(plan.wait(1000), Some(FIRST));
        // Changing the time does not delay the first check.
        plan.set(Some("4"));
        assert_eq!(plan.wait(1000), Some(FIRST));
        plan.failed(40_000);
        assert_eq!(plan.wait(40_000), Some(RETRY));
        assert!(!plan.found(50_000, old, old));
        assert_eq!(plan.wait(50_000), Some(4 * HOUR));
        assert!(plan.found(60_000, new, old));
        assert!(!plan.found(70_000, new, old));
        plan.set(Some("2"));
        plan.later(80_000);
        assert_eq!(plan.wait(80_000), Some(2 * HOUR));
        assert!(plan.found(90_000, new, old));
        // A shorter time counts from the last check on.
        plan.set(None);
        assert_eq!(plan.wait(90_000 + HOUR), Some(0));
        plan.set(Some("0"));
        assert_eq!(plan.wait(u64::MAX), None);
        plan.set(Some("1"));
        assert_eq!(plan.wait(90_000), Some(HOUR));
    }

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
