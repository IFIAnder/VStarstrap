import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const scriptDir = path.dirname(fileURLToPath(import.meta.url));
const projectRoot = path.resolve(scriptDir, "..");
const resourcesDir = path.join(projectRoot, "src-tauri", "resources");
const targetExe = path.join(resourcesDir, "ffmpeg.exe");
const targetLicense = path.join(resourcesDir, "ffmpeg-license.txt");

const DEFAULT_URL =
  "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-lgpl.zip";
const DEFAULT_LICENSE_NOTICE =
  "FFmpeg (https://ffmpeg.org) — bundled LGPL Windows build from FFmpeg-Builds.\n" +
  "Licensed under the GNU Lesser General Public License (LGPL) version 2.1 or later.\n" +
  "See https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html for full license terms.\n";

function isNonEmptyFile(filePath) {
  try {
    return fs.statSync(filePath).size > 0;
  } catch {
    return false;
  }
}

function verifyGfxcapture(exePath) {
  if (process.platform !== "win32") return;
  const res = spawnSync(exePath, ["-hide_banner", "-h", "filter=gfxcapture"], {
    encoding: "utf8",
    windowsHide: true,
    timeout: 15000,
  });
  if (res.error) {
    throw new Error(`无法运行 ${exePath} 验证 gfxcapture：${res.error.message}`);
  }
  const output = `${res.stdout ?? ""}\n${res.stderr ?? ""}`;
  const required = ["hwnd", "hmonitor", "display_border"];
  const missing = required.filter((k) => !output.includes(k));
  if (res.status !== 0 || missing.length > 0) {
    throw new Error(
      `指定的 ffmpeg.exe 不支持完整的 gfxcapture 滤镜（缺少：${missing.join(", ") || "gfxcapture"}）。` +
      `请使用 FFmpeg master / 8.0+ 的 Windows 构建版本。`,
    );
  }
}

function findFileRecursive(dir, targetNameLower) {
  const entries = fs.readdirSync(dir, { withFileTypes: true });
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      const hit = findFileRecursive(full, targetNameLower);
      if (hit) return hit;
    } else if (entry.isFile() && entry.name.toLowerCase() === targetNameLower) {
      return full;
    }
  }
  return null;
}

function extractArchive(zipPath, destDir) {
  if (process.platform === "win32") {
    // Prefer built-in bsdtar (fast and avoids PS 5.1 loading PS 7's Archive module on GitHub runners).
    const tar = spawnSync("tar.exe", ["-xf", zipPath, "-C", destDir], {
      stdio: "inherit",
      windowsHide: true,
    });
    if (!tar.error && tar.status === 0) return;

    const z = zipPath.replace(/'/g, "''");
    const d = destDir.replace(/'/g, "''");
    const ps = spawnSync(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        `Add-Type -AssemblyName System.IO.Compression.FileSystem; [System.IO.Compression.ZipFile]::ExtractToDirectory('${z}', '${d}')`,
      ],
      { stdio: "inherit", windowsHide: true },
    );
    if (ps.error || ps.status !== 0) {
      throw new Error(`解压 FFmpeg 压缩包失败（exit ${ps.status ?? "unknown"}）`);
    }
  } else {
    const res = spawnSync("unzip", ["-oq", zipPath, "-d", destDir], { stdio: "inherit" });
    if (res.error || res.status !== 0) {
      throw new Error(`解压 FFmpeg 压缩包失败（exit ${res.status ?? "unknown"}）`);
    }
  }
}

async function downloadFile(url, destPath) {
  console.log(`[vstarstrap] 正在下载 FFmpeg LGPL 构建包：${url}`);
  const resp = await fetch(url, {
    redirect: "follow",
    headers: { "User-Agent": "VStarstrap-Build/1.0" },
  });
  if (!resp.ok) {
    throw new Error(`下载 FFmpeg 失败：HTTP ${resp.status} ${resp.statusText}`);
  }
  const buf = Buffer.from(await resp.arrayBuffer());
  if (buf.length === 0) {
    throw new Error("下载的 FFmpeg 压缩包为空");
  }
  fs.writeFileSync(destPath, buf);
}

async function main() {
  const force = process.argv.includes("--force");
  fs.mkdirSync(resourcesDir, { recursive: true });

  const overrideBin = process.env.VSTARSTRAP_FFMPEG_BIN?.trim().replace(/^"|"$/g, "");
  if (overrideBin) {
    const resolved = path.resolve(projectRoot, overrideBin);
    if (!isNonEmptyFile(resolved)) {
      throw new Error(`VSTARSTRAP_FFMPEG_BIN 指向的文件不存在或为空：${resolved}`);
    }
    verifyGfxcapture(resolved);
    fs.copyFileSync(resolved, targetExe);
    const nearbyLicense =
      [
        path.join(path.dirname(resolved), "LICENSE.txt"),
        path.join(path.dirname(resolved), "..", "LICENSE.txt"),
        path.join(path.dirname(resolved), "LICENSE"),
        path.join(path.dirname(resolved), "..", "LICENSE"),
      ].find(isNonEmptyFile) ?? null;
    if (nearbyLicense) {
      fs.copyFileSync(nearbyLicense, targetLicense);
    } else if (!isNonEmptyFile(targetLicense)) {
      fs.writeFileSync(targetLicense, DEFAULT_LICENSE_NOTICE, "utf8");
    }
    console.log(`[vstarstrap] 已从本地路径准备内置 FFmpeg：${resolved}`);
    return;
  }

  if (!force && isNonEmptyFile(targetExe) && isNonEmptyFile(targetLicense)) {
    verifyGfxcapture(targetExe);
    console.log(`[vstarstrap] 内置 FFmpeg 已就绪：${targetExe}`);
    return;
  }

  const downloadUrl = process.env.VSTARSTRAP_FFMPEG_URL?.trim() || DEFAULT_URL;
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "vstarstrap-ffmpeg-"));
  try {
    const zipPath = path.join(tmpDir, "ffmpeg.zip");
    const extractDir = path.join(tmpDir, "extracted");
    fs.mkdirSync(extractDir, { recursive: true });

    await downloadFile(downloadUrl, zipPath);
    console.log("[vstarstrap] 正在提取 ffmpeg.exe 与许可文件...");
    extractArchive(zipPath, extractDir);

    const extractedExe = findFileRecursive(extractDir, "ffmpeg.exe");
    if (!extractedExe || !isNonEmptyFile(extractedExe)) {
      throw new Error("压缩包中未找到 ffmpeg.exe");
    }
    verifyGfxcapture(extractedExe);
    fs.copyFileSync(extractedExe, targetExe);

    const extractedLicense =
      findFileRecursive(extractDir, "license.txt") ??
      findFileRecursive(extractDir, "license");
    if (extractedLicense && isNonEmptyFile(extractedLicense)) {
      fs.copyFileSync(extractedLicense, targetLicense);
    } else {
      fs.writeFileSync(targetLicense, DEFAULT_LICENSE_NOTICE, "utf8");
    }
    const mb = (fs.statSync(targetExe).size / (1024 * 1024)).toFixed(1);
    console.log(`[vstarstrap] 内置 FFmpeg 准备完成（${mb} MB）：${targetExe}`);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
}

main().catch((err) => {
  console.error(`[vstarstrap] ${err instanceof Error ? err.message : String(err)}`);
  process.exitCode = 1;
});
