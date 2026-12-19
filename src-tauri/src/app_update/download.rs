//! GH Proxy transports only public installer bytes. Release metadata, digests
//! and SHA256SUMS.txt are always fetched independently from GitHub.
use super::{github_redirects, InstallerAsset, ASSET_BASE};
use reqwest::{Client, Response, StatusCode};
use std::{
    cell::Cell,
    fs::File,
    io::{Seek, SeekFrom, Write},
    path::Path,
    time::Duration,
};
use tempfile::NamedTempFile;

const GH_PROXY: &str = "https://gh-proxy.org/";
const PROBE_BYTES: u64 = 256 * 1024;
const HEAD_START: Duration = Duration::from_secs(3);

#[cfg(windows)]
fn prefer_proxy() -> bool {
    // Local region setting, not display language or an IP geolocation request.
    let mut region = [0u16; 16];
    let len = unsafe {
        windows_sys::Win32::Globalization::GetUserDefaultGeoName(
            region.as_mut_ptr(),
            region.len() as i32,
        )
    };
    len > 0 && region[..3] == [b'C' as u16, b'N' as u16, 0]
}

#[cfg(not(windows))]
fn prefer_proxy() -> bool {
    false
}

fn routes(asset: &InstallerAsset, proxy_first: bool) -> Result<[String; 2], String> {
    // Only the exact, already vetted repository/tag/file can go to GH Proxy.
    // Never forward an API URL or a signed redirect URL from GitHub's CDN.
    let (tag, name) = asset
        .url
        .strip_prefix(ASSET_BASE)
        .and_then(|s| s.strip_prefix('/'))
        .and_then(|s| s.split_once('/'))
        .ok_or("安装包地址无效")?;
    if super::parse_version(tag).is_none()
        || name != asset.name
        || !name.ends_with("-setup.exe")
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-+".contains(&c))
    {
        return Err("安装包地址无效".into());
    }
    let mut urls = [asset.url.clone(), format!("{GH_PROXY}{}", asset.url)];
    if proxy_first {
        urls.swap(0, 1);
    }
    Ok(urls)
}

struct Stream {
    response: Response,
    prefix: Vec<u8>,
    end: u64, // exclusive, also when a server ignores Range and sends the whole file
}

fn network(error: reqwest::Error) -> String {
    format!("下载安装包失败：{}", error.without_url())
}

async fn request(
    client: &Client,
    url: &str,
    start: u64,
    end: u64,
    size: u64,
) -> Result<Stream, String> {
    let mut req = client.get(url).header("Accept-Encoding", "identity");
    if start != 0 || end != size {
        req = req.header("Range", format!("bytes={start}-{}", end - 1));
    }
    let response = req.send().await.map_err(network)?;
    let end = match response.status() {
        StatusCode::OK if start == 0 => size,
        StatusCode::PARTIAL_CONTENT => {
            let range = format!("bytes {start}-{}/{size}", end - 1);
            if response
                .headers()
                .get("Content-Range")
                .and_then(|v| v.to_str().ok())
                != Some(&range)
            {
                return Err("安装包分段位置不符".into());
            }
            end
        }
        code => return Err(format!("下载安装包失败：HTTP {code}")),
    };
    if response
        .content_length()
        .is_some_and(|len| len != end - start)
    {
        return Err("安装包大小不符".into());
    }
    Ok(Stream {
        response,
        prefix: Vec::new(),
        end,
    })
}

async fn open(client: &Client, url: &str, size: u64) -> Result<Stream, String> {
    let end = if size >= 8 * 1024 * 1024 {
        size / 4
    } else {
        size
    };
    let mut stream = request(client, url, 0, end, size).await?;
    // Some routes acknowledge the GET and then stall. Compare actual bytes,
    // keeping the winning stream and the prefix we've already downloaded.
    while (stream.prefix.len() as u64) < PROBE_BYTES.min(stream.end) {
        let bytes = stream
            .response
            .chunk()
            .await
            .map_err(network)?
            .ok_or("安装包下载不完整")?;
        stream.prefix.extend_from_slice(&bytes);
        if stream.prefix.len() as u64 > stream.end
            || (stream.prefix.len() >= 2 && !stream.prefix.starts_with(b"MZ"))
        {
            return Err("安装包格式或大小不符".into());
        }
    }
    Ok(stream)
}

// A healthy preferred route never contacts the backup. An error on the
// backup must not cancel a slow but still viable preferred connection.
async fn choose(
    client: &Client,
    urls: &[String; 2],
    size: u64,
    grace: Duration,
) -> (usize, Result<Stream, String>) {
    let first = open(client, &urls[0], size);
    tokio::pin!(first);
    if let Ok(result) = tokio::time::timeout(grace, &mut first).await {
        return (0, result);
    }
    tokio::select! {
        result = first => (0, result),
        Ok(stream) = open(client, &urls[1], size) => (1, Ok(stream)),
    }
}

enum Failure {
    Source(String),
    Disk(std::io::Error),
}

struct Download<'a> {
    client: &'a Client,
    url: &'a str,
    size: u64,
    file: &'a File,
    progress: &'a Cell<u64>,
}

impl Download<'_> {
    // All four futures run on the same task (try_join!), with no await between
    // seek and write. No detached downloaders or whole-file buffers on cancel.
    fn write(&self, offset: &mut u64, end: u64, bytes: &[u8]) -> Result<(), Failure> {
        let len = bytes.len() as u64;
        if *offset + len > end {
            return Err(Failure::Source("安装包超出预期大小".into()));
        }
        let mut file = self.file;
        file.seek(SeekFrom::Start(*offset)).map_err(Failure::Disk)?;
        file.write_all(bytes).map_err(Failure::Disk)?;
        *offset += len;
        self.progress.set(self.progress.get() + len);
        Ok(())
    }

    async fn part(&self, mut offset: u64, end: u64, first: Option<Stream>) -> Result<(), Failure> {
        let mut attempts = 0;
        let mut pending = first;
        loop {
            let stream = match pending.take() {
                Some(stream) => stream,
                None => request(self.client, self.url, offset, end, self.size)
                    .await
                    .map_err(Failure::Source)?,
            };
            if stream.end != end {
                return Err(Failure::Source("安装包分段不符".into()));
            }
            let mut response = stream.response;
            if !stream.prefix.is_empty() {
                self.write(&mut offset, end, &stream.prefix)?;
            }
            let error = loop {
                match response.chunk().await {
                    Ok(Some(bytes)) => self.write(&mut offset, end, &bytes)?,
                    Ok(None) if offset == end => return Ok(()),
                    Ok(None) => break "安装包下载不完整".into(),
                    Err(e) => break network(e),
                }
            };
            // Resume only the interrupted range, on the same source. A server
            // that ignores the new offset is rejected by request().
            if offset == 0 || offset >= end || attempts >= 2 {
                return Err(Failure::Source(error));
            }
            attempts += 1;
        }
    }
}

async fn receive(
    client: &Client,
    url: &str,
    stream: Result<Stream, String>,
    asset: &InstallerAsset,
    dir: &Path,
    progress: &Cell<u64>,
) -> Result<NamedTempFile, Failure> {
    use Failure::*;
    let stream = stream.map_err(Source)?;
    let mut tmp = NamedTempFile::new_in(dir).map_err(Disk)?;
    let job = Download {
        client,
        url,
        size: asset.size,
        file: tmp.as_file(),
        progress,
    };
    let n = stream.end;
    if n == asset.size {
        job.part(0, n, Some(stream)).await?;
    } else {
        tokio::try_join!(
            job.part(0, n, Some(stream)),
            job.part(n, 2 * n, None),
            job.part(2 * n, 3 * n, None),
            job.part(3 * n, asset.size, None)
        )?;
    }
    tmp.as_file_mut().rewind().map_err(Disk)?;
    asset.check_contents(tmp.as_file_mut()).map_err(Source)?;
    Ok(tmp)
}

async fn transfer(
    client: &Client,
    urls: &[String; 2],
    asset: &InstallerAsset,
    dir: &Path,
    progress: &Cell<u64>,
    grace: Duration,
) -> Result<NamedTempFile, String> {
    let (winner, stream) = choose(client, urls, asset.size, grace).await;
    let started = stream.is_ok();
    let first_error = match receive(client, &urls[winner], stream, asset, dir, progress).await {
        Ok(tmp) => return Ok(tmp),
        Err(Failure::Disk(e)) => return Err(crate::io_error(e)),
        Err(Failure::Source(e)) => e,
    };
    // A failed connection should still get parallel downloads on the backup.
    // If a transfer failed after starting, retry in compatibility mode instead.
    // Never mix sources or replace a previously verified cache on failure.
    progress.set(0);
    let url = &urls[1 - winner];
    let retry = if started {
        request(client, url, 0, asset.size, asset.size).await
    } else {
        open(client, url, asset.size).await
    };
    receive(client, url, retry, asset, dir, progress)
        .await
        .map_err(|err| match err {
            Failure::Disk(e) => crate::io_error(e),
            Failure::Source(e) => format!("GitHub 和 GH Proxy 均下载失败：{first_error}；{e}"),
        })
}

pub(super) async fn fetch(
    asset: &InstallerAsset,
    version: &str,
    dir: &Path,
    progress: &mut impl FnMut(u8) -> Result<(), String>,
) -> Result<NamedTempFile, String> {
    let urls = routes(asset, prefer_proxy())?;
    let client = Client::builder()
        .user_agent(format!("VStarstrap/{version}"))
        .https_only(true)
        .referer(false)
        .redirect(github_redirects())
        .connect_timeout(Duration::from_secs(8))
        .read_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60 * 60))
        .build()
        .map_err(network)?;
    run(&client, &urls, asset, dir, progress).await
}

async fn run(
    client: &Client,
    urls: &[String; 2],
    asset: &InstallerAsset,
    dir: &Path,
    progress: &mut impl FnMut(u8) -> Result<(), String>,
) -> Result<NamedTempFile, String> {
    let downloaded = Cell::new(0);
    let task = transfer(client, urls, asset, dir, &downloaded, HEAD_START);
    tokio::pin!(task);
    // Keep installer cancellation responsive even during DNS/TLS or a stall.
    loop {
        tokio::select! {
            result = &mut task => return result,
            _ = tokio::time::sleep(Duration::from_millis(150)) => progress((downloaded.get() * 100 / asset.size).min(99) as u8)?,
        }
    }
}

#[cfg(test)]
mod tests;
