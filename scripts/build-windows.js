import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const scriptDir = path.dirname(fileURLToPath(import.meta.url));
const projectRoot = path.resolve(scriptDir, "..");
const isWindows = process.platform === "win32";
const defaultThumbprint = "1824D95CE3B28028086F36F63380DED866FBFF2F";
const thumbprint = (process.env.VSTARSTRAP_SIGN_THUMBPRINT || defaultThumbprint)
  .replace(/[^0-9A-Fa-f]/g, "")
  .toUpperCase();
const signScript = "..\\scripts\\sign-windows.ps1";
const shimSource = path.join(scriptDir, "signtool-shim.rs");
const shimPath = path.join(projectRoot, ".tools", "signtool.exe");
const nsisDir = path.join(projectRoot, "src-tauri", "target", "release", "bundle", "nsis");

// Windows PowerShell 5.1 cannot load its Security module (Cert: drive, Set-AuthenticodeSignature)
// when the inherited PSModulePath starts with PowerShell 7 directories, which is the case when
// Node is itself started from PowerShell 7. Give the signing children a clean module path.
const winPsModulePath = [
  path.join(process.env.SystemRoot || "C:\\Windows", "System32", "WindowsPowerShell", "v1.0", "Modules"),
  path.join(process.env.ProgramFiles || "C:\\Program Files", "WindowsPowerShell", "Modules"),
].join(";");

const runTauriBuild = (extraArgs, extraEnv = {}) => {
  const result = spawnSync(
    process.execPath,
    [path.join(scriptDir, "run-tauri.js"), "build", ...extraArgs],
    {
      cwd: projectRoot,
      stdio: "inherit",
      windowsHide: true,
      env: { ...process.env, ...extraEnv },
    },
  );
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
};

function hasSigningCertificate() {
  if (!isWindows || !/^[0-9A-F]{40}$/.test(thumbprint)) return false;
  const probe = [
    `$c = @(Get-ChildItem Cert:\\LocalMachine\\My, Cert:\\CurrentUser\\My -ErrorAction SilentlyContinue | Where-Object { $_.Thumbprint -eq '${thumbprint}' -and $_.HasPrivateKey })`,
    "if ($c.Count -gt 0) { exit 0 } else { exit 1 }",
  ].join("; ");
  const result = spawnSync(
    "powershell.exe",
    ["-NoProfile", "-NonInteractive", "-Command", probe],
    {
      cwd: projectRoot,
      stdio: "ignore",
      windowsHide: true,
      env: { ...process.env, PSModulePath: winPsModulePath },
    },
  );
  return !result.error && result.status === 0;
}

function findRustc() {
  const candidates = [];
  const override = process.env.VSTARSTRAP_RUST_BIN?.trim().replace(/^"|"$/g, "");
  if (override) candidates.push(path.join(path.resolve(projectRoot, override), "rustc.exe"));
  for (const entry of (process.env.PATH ?? "")
    .split(path.delimiter)
    .map((value) => value.trim().replace(/^"|"$/g, ""))
    .filter(Boolean)) {
    candidates.push(path.join(entry, "rustc.exe"));
  }
  const cargoHome = process.env.CARGO_HOME || path.join(os.homedir(), ".cargo");
  candidates.push(path.join(cargoHome, "bin", "rustc.exe"));
  const rustupHome = process.env.RUSTUP_HOME || path.join(os.homedir(), ".rustup");
  try {
    const toolchains = fs.readdirSync(path.join(rustupHome, "toolchains"))
      .filter((name) => name.startsWith("stable"))
      .concat(
        fs.readdirSync(path.join(rustupHome, "toolchains")).filter((name) => !name.startsWith("stable")),
      );
    for (const name of toolchains) {
      candidates.push(path.join(rustupHome, "toolchains", name, "bin", "rustc.exe"));
    }
  } catch {
    // No rustup toolchains directory; PATH and CARGO_HOME candidates remain.
  }
  return candidates.find((candidate) => fs.existsSync(candidate)) ?? null;
}

// Tauri's Windows bundler calls `signtool verify /pa <file>` before signing resources
// even when a custom signing command is configured. Build a tiny WinVerifyTrust shim
// and point TAURI_WINDOWS_SIGNTOOL_PATH at it so bundling does not require the Windows SDK.
function ensureSigntoolShim() {
  if (
    fs.existsSync(shimPath) &&
    fs.statSync(shimPath).mtimeMs >= fs.statSync(shimSource).mtimeMs
  ) {
    return shimPath;
  }
  const rustc = findRustc();
  if (!rustc) {
    throw new Error(
      "rustc was not found, so the signtool verification shim could not be built. " +
      "Set VSTARSTRAP_RUST_BIN to the Rust toolchain bin directory.",
    );
  }
  const env = { ...process.env };
  const pathKey = Object.keys(env).find((key) => key.toLowerCase() === "path") ?? "PATH";
  const bins = [path.dirname(rustc), path.join(projectRoot, ".tools", "mingw64", "bin")].filter(
    (dir) => fs.existsSync(dir),
  );
  env[pathKey] = [...bins, env[pathKey] ?? ""].join(path.delimiter);
  fs.mkdirSync(path.dirname(shimPath), { recursive: true });
  console.log("[vstarstrap] Building signtool verification shim");
  const result = spawnSync(rustc, ["-O", "-o", shimPath, shimSource], {
    cwd: projectRoot,
    env,
    stdio: "inherit",
    windowsHide: true,
  });
  if (result.error) throw result.error;
  if (result.status !== 0 || !fs.existsSync(shimPath)) {
    throw new Error("failed to build the signtool verification shim");
  }
  return shimPath;
}

function verifyArtifacts() {
  // The bundler restores the unsigned main binary after packaging, so only the
  // installers are still signed on disk; the signed app binary lives inside them.
  const artifacts = [];
  if (fs.existsSync(nsisDir)) {
    for (const name of fs.readdirSync(nsisDir)) {
      if (name.toLowerCase().endsWith(".exe")) artifacts.push(path.join(nsisDir, name));
    }
  }
  if (artifacts.length === 0) throw new Error(`no NSIS installer was produced in ${nsisDir}`);
  const list = artifacts.map((file) => `'${file.replace(/'/g, "''")}'`).join(",");
  const check = [
    `$failed = $false`,
    `foreach ($file in @(${list})) {`,
    `  $signature = Get-AuthenticodeSignature -LiteralPath $file`,
    `  Write-Host ("[vstarstrap] " + (Split-Path $file -Leaf) + ": " + $signature.Status + " / " + $signature.SignerCertificate.Subject)`,
    `  if ($signature.Status -ne 'Valid') { $failed = $true }`,
    `}`,
    `if ($failed) { exit 1 }`,
  ].join("\n");
  const result = spawnSync(
    "powershell.exe",
    ["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", check],
    {
      cwd: projectRoot,
      stdio: "inherit",
      windowsHide: true,
      env: { ...process.env, PSModulePath: winPsModulePath },
    },
  );
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error("code signature verification failed for a build artifact");
}

function main() {
  if (!hasSigningCertificate()) {
    console.warn(
      "[vstarstrap] Code signing certificate not found in the Windows certificate stores; " +
      "building an unsigned installer.",
    );
    runTauriBuild([]);
    return;
  }

  const shim = ensureSigntoolShim();
  const signCommandConfig = {
    bundle: {
      windows: {
        signCommand: {
          cmd: "powershell.exe",
          args: ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", signScript, "%1"],
        },
      },
    },
  };
  console.log(`[vstarstrap] Code signing enabled (certificate ${thumbprint})`);
  runTauriBuild(["--config", JSON.stringify(signCommandConfig)], {
    TAURI_WINDOWS_SIGNTOOL_PATH: shim,
    VSTARSTRAP_SIGN_THUMBPRINT: thumbprint,
    PSModulePath: winPsModulePath,
  });
  verifyArtifacts();
}

try {
  main();
} catch (error) {
  console.error(`[vstarstrap] ${error instanceof Error ? error.message : String(error)}`);
  process.exitCode = 1;
}
