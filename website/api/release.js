const repository = 'IFIAnder/VStarStrap';
const source = `https://api.github.com/repos/${repository}/releases`;
const github = `https://github.com/${repository}/releases`;

// The repository controls the release, but arbitrary URLs in its metadata must
// never become a download link. Accept only uploaded x64 NSIS assets on this tag.
export function selectRelease(release, preview = false) {
  if (release?.draft || Boolean(release?.prerelease) !== preview) return { status: 'unpublished' };
  const { tag_name: tag, published_at: published, assets } = release;
  if (typeof tag !== 'string' || !/^\w[\w.+-]{0,79}$/.test(tag) ||
      !Array.isArray(assets) || !Number.isFinite(Date.parse(published))) {
    throw new Error('Invalid GitHub release');
  }
  const info = { tag, published, page: `${github}/tag/${tag}` };
  const asset = assets.find(a => a?.state === 'uploaded' && a.size > 0 && Number.isSafeInteger(a.size) &&
    /^VStarStrap_[0-9][\w.+-]*_x64-setup\.exe$/i.test(a.name) &&
    a.browser_download_url === `${github}/download/${tag}/${a.name}`);
  if (!asset) return { status: 'missing', ...info };
  return {
    status: 'ready', ...info, name: asset.name, bytes: asset.size, url: asset.browser_download_url,
    sha256: /^sha256:[a-f0-9]{64}$/i.test(asset.digest) ? asset.digest.slice(7) : null,
  };
}

// A new prerelease may be public while the Windows build is still uploading.
// In that case retain the most recently published, downloadable test build.
function selectPreview(releases) {
  if (!Array.isArray(releases)) throw new Error('Invalid GitHub releases');
  const candidates = releases.filter(r => r?.prerelease === true && !r.draft)
    .sort((a, b) => Date.parse(b.published_at) - Date.parse(a.published_at));
  for (const item of candidates) {
    const preview = selectRelease(item, true);
    if (preview.status === 'ready') return preview;
  }
  return null;
}

async function readChannel(preview) {
  const result = await fetch(source + (preview ? '?per_page=20' : '/latest'), {
    headers: { Accept: 'application/vnd.github+json', 'User-Agent': 'VStarStrap-website' },
    signal: AbortSignal.timeout(6500), redirect: 'error',
  });
  if (!preview && result.status === 404) return { status: 'unpublished' };
  if (!result.ok) throw new Error('GitHub unavailable');
  const json = await result.json();
  return preview ? selectPreview(json) : selectRelease(json);
}

export default async function release(req, res) {
  res.setHeader('Content-Type', 'application/json; charset=utf-8');
  res.setHeader('Cache-Control', 'no-store');
  if (req.method !== 'GET' && req.method !== 'HEAD') {
    res.setHeader('Allow', 'GET, HEAD');
    res.statusCode = 405;
    return res.end(JSON.stringify({ status: 'method-not-allowed' }));
  }
  // Keep the stable contract at the top level for older, cached clients.
  const [stable, preview] = await Promise.allSettled([readChannel(false), readChannel(true)]);
  let data = stable.value ?? { status: 'error' };
  if (preview.value) data.preview = preview.value;
  if (stable.status === 'fulfilled' && preview.status === 'fulfilled') {
    res.setHeader('Cache-Control', 'public, max-age=0, must-revalidate');
    res.setHeader('Vercel-CDN-Cache-Control', 'public, s-maxage=300');
  } else if (!data.preview && data.status !== 'ready') {
    res.statusCode = 502;
    data = { status: 'error' };
  }
  res.end(req.method === 'HEAD' ? undefined : JSON.stringify(data));
}
