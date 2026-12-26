use super::{GithubRelease, LlaError, Result};
use semver::Version;
use std::io::Read;

const RELEASES: &str = "https://api.github.com/repos/chaqchase/lla/releases";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReleaseRequest {
    Stable,
    Preview,
    Exact(Version),
}

fn is_preview(version: &Version) -> bool {
    version.build.is_empty()
        && version.pre.strip_prefix("preview.").is_some_and(|n| {
            // SemVer parsing already rejects leading zeroes in numeric identifiers.
            !n.is_empty() && n != "0" && n.bytes().all(|b| b.is_ascii_digit())
        })
}

fn released_version(release: &GithubRelease) -> Option<Version> {
    if release.draft {
        return None;
    }
    let version = Version::parse(release.tag_name.strip_prefix('v')?).ok()?;
    let is_prerelease = !version.pre.is_empty();
    (release.prerelease == is_prerelease).then_some(version)
}

impl ReleaseRequest {
    pub(crate) fn upgrade(
        channel: Option<&str>,
        pin: Option<&str>,
        installed: &str,
    ) -> Result<Self> {
        if let Some(pin) = pin {
            let pin = pin.trim();
            return Version::parse(pin.strip_prefix('v').unwrap_or(pin))
                .map(Self::Exact)
                .map_err(|_| LlaError::Other("Expected a release version such as v0.9.3".into()));
        }
        match channel {
            Some("preview") => Ok(Self::Preview),
            Some("stable") => Ok(Self::Stable),
            None if Version::parse(installed).is_ok_and(|v| is_preview(&v)) => Ok(Self::Preview),
            None => Ok(Self::Stable),
            Some(_) => Err(LlaError::Other("Choose stable or preview".into())),
        }
    }

    // Match prebuilt plugins to this preview, even if a newer preview exists.
    pub(super) fn plugins(installed: &str) -> Self {
        match Version::parse(installed) {
            Ok(version) if is_preview(&version) => Self::Exact(version),
            _ => Self::Stable,
        }
    }

    pub(super) fn label(&self) -> String {
        match self {
            Self::Stable => "latest stable".into(),
            Self::Preview => "latest preview".into(),
            Self::Exact(version) => format!("v{version}"),
        }
    }

    pub(super) fn url(&self) -> String {
        match self {
            Self::Stable => format!("{RELEASES}/latest"),
            Self::Preview => format!("{RELEASES}?per_page=100"),
            Self::Exact(version) => format!("{RELEASES}/tags/v{version}"),
        }
    }

    pub(super) fn resolve(&self, reader: impl Read, installed: &str) -> Result<GithubRelease> {
        let invalid = |err| LlaError::Other(format!("Invalid release metadata: {err}"));
        if self == &Self::Preview {
            let releases: Vec<GithubRelease> = serde_json::from_reader(reader).map_err(invalid)?;
            return select_preview(releases, installed);
        }
        let release: GithubRelease = serde_json::from_reader(reader).map_err(invalid)?;
        let version = released_version(&release);
        let matches = match self {
            Self::Stable => version.is_some_and(|v| v.pre.is_empty() && v.build.is_empty()),
            Self::Exact(requested) => version.as_ref() == Some(requested),
            Self::Preview => unreachable!(),
        };
        if !matches {
            return Err(LlaError::Other(format!(
                "Expected a published {} release",
                self.label()
            )));
        }
        Ok(release)
    }
}

fn select_preview(releases: Vec<GithubRelease>, installed: &str) -> Result<GithubRelease> {
    let mut stable = None;
    let mut preview: Option<(Version, GithubRelease)> = None;
    for release in releases.into_iter().take(100) {
        let Some(version) = released_version(&release) else {
            continue;
        };
        if version.pre.is_empty() && version.build.is_empty() {
            stable = stable.max(Some(version));
        } else if is_preview(&version) && preview.as_ref().is_none_or(|(best, _)| version > *best) {
            preview = Some((version, release));
        }
    }
    let Some((version, release)) = preview.filter(|(v, _)| stable.as_ref().is_none_or(|s| v > s))
    else {
        return Err(LlaError::Other(
            "No current preview is available. Use 'lla upgrade --channel stable' for the latest stable release.".into(),
        ));
    };
    if Version::parse(installed).is_ok_and(|current| version < current) {
        return Err(LlaError::Other(
            "The available preview is older than this build. Use --version to request a specific release.".into(),
        ));
    }
    Ok(release)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn entry(tag: &str, prerelease: bool) -> Value {
        json!({"tag_name":tag, "draft":false, "prerelease":prerelease, "assets":[]})
    }

    #[test]
    fn upgrades_follow_the_binary_while_plugins_match_its_exact_preview() {
        let installed = "0.9.4-preview.9";
        assert_eq!(
            ReleaseRequest::upgrade(None, None, installed).unwrap(),
            ReleaseRequest::Preview
        );
        assert_eq!(
            ReleaseRequest::upgrade(None, None, "0.9.3").unwrap(),
            ReleaseRequest::Stable
        );
        assert_eq!(
            ReleaseRequest::upgrade(None, None, "0.9.4-rc.1").unwrap(),
            ReleaseRequest::Stable
        );
        assert_eq!(
            ReleaseRequest::plugins(installed).url(),
            format!("{RELEASES}/tags/v{installed}")
        );
        assert_eq!(
            ReleaseRequest::plugins("0.9.3").url(),
            format!("{RELEASES}/latest")
        );
        assert_eq!(
            ReleaseRequest::Preview.url(),
            format!("{RELEASES}?per_page=100")
        );
    }

    #[test]
    fn preview_orders_versions_numerically_and_ignores_unrelated_or_unpublished_releases() {
        let mut draft = entry("v1.0.0-preview.1", true);
        draft["draft"] = json!(true);
        let list = json!([
            draft,
            entry("v0.10.0-preview.2", true),
            entry("v0.10.0-preview.10", true),
            entry("v0.9.4-preview.99", true),
            entry("v0.9.3", false),
            entry("v1.0.0-preview.1", false),
            entry("v1.0.0", true),
            entry("v1.0.0-preview.0", true),
            entry("v1.0.0-preview.09", true),
            entry("v1.0.0-preview.1+build", true),
            entry("v1.0.0-preview.1.1", true),
            entry("v1.0.0-beta.1", true),
            entry("1.0.0-preview.1", true)
        ])
        .to_string();
        let selected = ReleaseRequest::Preview
            .resolve(list.as_bytes(), "0.9.3")
            .unwrap();
        assert_eq!(selected.tag_name, "v0.10.0-preview.10");
    }

    #[test]
    fn preview_never_falls_back_to_stable_or_rolls_back() {
        let preview = entry("v0.9.4-preview.1", true);
        for releases in [
            json!([]),
            json!([entry("v0.9.3", false)]),
            json!([entry("v0.9.4", false), preview]),
            json!([preview, entry("v1.0.0", false)]),
        ] {
            assert!(ReleaseRequest::Preview
                .resolve(releases.to_string().as_bytes(), "0.9.3")
                .is_err());
        }
        let one = json!([preview]).to_string();
        assert!(ReleaseRequest::Preview
            .resolve(one.as_bytes(), "0.9.4-preview.2")
            .is_err());
        assert!(ReleaseRequest::Preview
            .resolve(one.as_bytes(), "0.9.4")
            .is_err());
        assert!(ReleaseRequest::Preview
            .resolve(b"{}".as_slice(), "0.9.3")
            .is_err());
    }

    #[test]
    fn preview_considers_only_the_first_page() {
        let mut list = vec![entry("v0.9.3", false); 100];
        list.push(entry("v0.9.4-preview.1", true));
        let input = serde_json::to_vec(&list).unwrap();
        assert!(ReleaseRequest::Preview
            .resolve(input.as_slice(), "0.9.3")
            .is_err());
    }

    #[test]
    fn return_to_stable_and_exact_pins_validate_the_response() {
        let installed = "0.9.4-preview.2";
        let stable = ReleaseRequest::upgrade(Some("stable"), None, installed).unwrap();
        let old = entry("v0.9.3", false).to_string();
        assert!(stable.resolve(old.as_bytes(), installed).is_ok());
        assert!(stable
            .resolve(
                entry("v0.9.4-preview.1", true).to_string().as_bytes(),
                installed
            )
            .is_err());
        let mut draft = entry("v0.9.3", false);
        draft["draft"] = json!(true);
        assert!(stable
            .resolve(draft.to_string().as_bytes(), installed)
            .is_err());
        let pin = ReleaseRequest::upgrade(None, Some("0.9.3"), installed).unwrap();
        assert_eq!(pin.url(), format!("{RELEASES}/tags/v0.9.3"));
        assert!(pin.resolve(old.as_bytes(), installed).is_ok());
        assert!(pin
            .resolve(entry("v0.9.2", false).to_string().as_bytes(), installed)
            .is_err());
        assert!(ReleaseRequest::upgrade(None, Some("../latest"), installed).is_err());
    }
}
