use super::*;
use sha2::{Digest, Sha256};
use url::Url;
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const PAGE: &str = "https://github.com/NishantKhatri1983/SnapTool/releases/latest";
pub struct Offer {
    pub tag: String,
    url: Url,
    digest: String,
}
impl Offer {
    pub fn can_install(&self) -> bool {
        installed() && self.digest.len() == 71 && self.digest.starts_with("sha256:")
    }
}
pub enum Outcome {
    Current,
    Available(Offer),
    Ready(PathBuf, String),
}
fn version(tag: &str) -> Result<[u32; 3]> {
    let raw = tag
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['+', '-', ' '])
        .next()
        .unwrap();
    let parts = raw
        .split('.')
        .map(str::parse::<u32>)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    ensure!((2..=4).contains(&parts.len()), "Invalid release version");
    Ok([parts[0], parts[1], *parts.get(2).unwrap_or(&0)])
}
fn local(url: &Url) -> bool {
    url.scheme() == "http" && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}
fn parse(data: &Settings, feed: &Url) -> Result<Option<(String, Url, String)>> {
    if data.on("prerelease") || data.on("draft") {
        return Ok(None);
    }
    let tag = data.txt("tag_name");
    if version(tag)? <= version(VERSION)? {
        return Ok(None);
    }
    for a in data["assets"].as_array().context("Missing assets")? {
        let name = a.txt("name");
        if !name.starts_with("SnapTool-Setup-") || !name.ends_with(".exe") {
            continue;
        }
        let url = Url::parse(a.txt("browser_download_url"))?;
        ensure!(
            url.as_str()
                .to_lowercase()
                .starts_with("https://github.com/nishantkhatri1983/snaptool/releases/download/")
                || (local(feed) && local(&url) && feed.port() == url.port()),
            "Unexpected installer host"
        );
        return Ok(Some((
            tag.to_string(),
            url,
            a.txt("digest").to_ascii_lowercase(),
        )));
    }
    anyhow::bail!("Missing installer")
}
fn verify(bytes: &[u8], digest: &str) -> Result<()> {
    ensure!(
        format!("sha256:{:x}", Sha256::digest(bytes)) == digest,
        "Missing or incorrect installer checksum"
    );
    Ok(())
}
pub fn installed() -> bool {
    let Ok(exe) = env::current_exe() else {
        return false;
    };
    exe.starts_with(PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Programs"))
        && exe.with_file_name("unins000.exe").is_file()
}
pub fn check(s: &Settings) -> Result<Outcome> {
    let feed = Url::parse(s.txt("UpdateFeedUrl"))
        .ok()
        .filter(|u| u.scheme() == "https" || local(u))
        .unwrap_or(Url::parse(defaults().txt("UpdateFeedUrl"))?);
    let agent = client();
    let json = agent
        .get(feed.as_str())
        .call()?
        .body_mut()
        .read_json::<Settings>()?;
    let Some((tag, url, digest)) = parse(&json, &feed)? else {
        return Ok(Outcome::Current);
    };
    Ok(Outcome::Available(Offer { tag, url, digest }))
}
fn client() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(180)))
        .user_agent("SnapTool-updater")
        .build();
    ureq::Agent::new_with_config(config)
}
pub fn download(offer: Offer) -> Result<Outcome> {
    ensure!(
        offer.can_install(),
        "Missing installer checksum or portable installation"
    );
    let Offer { url, digest, .. } = offer;
    let agent = client();
    let bytes = agent
        .get(url.as_str())
        .call()?
        .body_mut()
        .with_config()
        .limit(150_000_000)
        .read_to_vec()?;
    verify(&bytes, &digest)?;
    let path = home().join("updates");
    fs::create_dir_all(&path)?;
    let file = path.join(format!("SnapTool-Setup-{}.exe", &digest[7..]));
    fs::write(&file, bytes)?;
    Ok(Outcome::Ready(file, digest))
}
pub fn install(path: &Path, digest: &str) -> Result<()> {
    ensure!(installed());
    verify(&fs::read(path)?, digest)?;
    Command::new(path)
        .args([
            "/SILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/CLOSEAPPLICATIONS",
        ])
        .arg(format!(
            "/LOG={}",
            home().join("update-install.log").display()
        ))
        .spawn()?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn feeds() {
        assert_eq!(version("v1.8.0+xyz").unwrap(), [1, 8, 0]);
        assert!(version("garbage").is_err());
        let url = Url::parse(defaults().txt("UpdateFeedUrl")).unwrap();
        let mut data = serde_json::json!({"tag_name":"v5.0.0","assets":[{"name":"SnapTool-Setup-5.0.0.exe","browser_download_url":"https://example.org/file"}]});
        assert!(parse(&data, &url).is_err());
        data["assets"][0]["browser_download_url"] =
            "https://github.com/NishantKhatri1983/SnapTool/releases/download/v5.0.0/a.exe".into();
        assert!(parse(&data, &url).unwrap().is_some());
        data["draft"] = true.into();
        assert!(parse(&data, &url).unwrap().is_none());
        let digest = format!("sha256:{:x}", Sha256::digest(b"test"));
        assert!(verify(b"test", &digest).is_ok());
        assert!(verify(b"other", &digest).is_err())
    }
}
