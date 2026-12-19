import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const scriptDir = path.dirname(fileURLToPath(import.meta.url));
const projectRoot = path.resolve(scriptDir, "..");
const isWindows = process.platform === "win32";
const executableNames = isWindows
  ? { cargo: "cargo.exe", rustc: "rustc.exe" }
  : { cargo: "cargo", rustc: "rustc" };

function canonicalPath(value) {
  const resolved = path.resolve(value).replace(/[\\/]+$/, "");
  return isWindows ? resolved.toLowerCase() : resolved;
}

function hasRustTools(binDir) {
  return Object.values(executableNames).every((name) => {
    try {
      return fs.statSync(path.join(binDir, name)).isFile();
    } catch {
      return false;
    }
  });
}

function rustupShimDirectories() {
  const homes = new Set([
    process.env.CARGO_HOME,
    path.join(os.homedir(), ".cargo"),
  ].filter(Boolean).map((home) => canonicalPath(path.join(home, "bin"))));
  return homes;
}

function findRustToolchain() {
  const override = process.env.VSTARSTRAP_RUST_BIN?.trim().replace(/^"|"$/g, "");
  if (override) {
    const binDir = path.resolve(projectRoot, override);
    if (!hasRustTools(binDir)) {
      throw new Error(
        `VSTARSTRAP_RUST_BIN points to "${binDir}", but cargo and rustc were not both found there. ` +
        `Set it to the Rust toolchain's bin directory.`,
      );
    }
    return binDir;
  }

  const shimDirs = rustupShimDirectories();
  const pathEntries = (process.env.PATH ?? "")
    .split(path.delimiter)
    .map((entry) => entry.trim().replace(/^"|"$/g, ""))
    .filter(Boolean);

  // Prefer a real toolchain already on PATH. ~/.cargo/bin is commonly only
  // rustup shims, which fail when rustup has no default toolchain configured.
  for (const entry of pathEntries) {
    const binDir = path.resolve(entry);
    if (!shimDirs.has(canonicalPath(binDir)) && hasRustTools(binDir)) {
      return binDir;
    }
  }

  // Rustup toolchains are real binaries and remain discoverable even when
  // ~/.cargo/bin is ahead of them (or the shim has no default configured).
  const rustupHome = process.env.RUSTUP_HOME || path.join(os.homedir(), ".rustup");
  const toolchainsDir = path.join(rustupHome, "toolchains");
  try {
    const toolchains = fs.readdirSync(toolchainsDir, { withFileTypes: true })
      .filter((entry) => entry.isDirectory())
      .map((entry) => ({ name: entry.name, binDir: path.join(toolchainsDir, entry.name, "bin") }))
      .filter(({ binDir }) => hasRustTools(binDir));

    const arch = { x64: "x86_64", arm64: "aarch64", ia32: "i686" }[process.arch] ?? process.arch;
    const platformHint = isWindows
      ? "windows"
      : process.platform === "darwin" ? "apple-darwin" : "unknown-linux";
    toolchains.sort((left, right) => {
      const score = ({ name }) =>
        (name.startsWith("stable") ? 100 : 0) +
        (name.includes(arch) ? 20 : 0) +
        (name.includes(platformHint) ? 10 : 0);
      return score(right) - score(left) || left.name.localeCompare(right.name);
    });
    if (toolchains.length > 0) return toolchains[0].binDir;
  } catch {
    // Fall through to the actionable setup error below.
  }

  return null;
}

function withProjectBuildTools(rustBin) {
  const env = { ...process.env };
  const extraBins = [rustBin];
  const mingwBin = path.join(projectRoot, ".tools", "mingw64", "bin");
  if (isWindows && fs.existsSync(mingwBin)) extraBins.push(mingwBin);

  const seen = new Set();
  const inheritedPath = Object.entries(env).find(([key]) => key.toLowerCase() === "path")?.[1] ?? "";
  const merged = [...extraBins, ...inheritedPath.split(path.delimiter)]
    .filter(Boolean)
    .filter((entry) => {
      const key = canonicalPath(entry);
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    });
  // Windows environment variable names are case-insensitive, but a plain JS
  // object created by spreading process.env is not. Preserve the original key
  // casing so CreateProcess receives exactly one PATH entry.
  const pathKey = Object.keys(env).find((key) => key.toLowerCase() === "path") ?? "PATH";
  for (const key of Object.keys(env)) {
    if (key.toLowerCase() === "path" && key !== pathKey) delete env[key];
  }
  env[pathKey] = merged.join(path.delimiter);
  return { env, mingwBin: extraBins.includes(mingwBin) ? mingwBin : null };
}

function stopChildTree(child, signal) {
  if (!child?.pid) return;
  if (isWindows) {
    const result = spawnSync("taskkill.exe", ["/PID", String(child.pid), "/T", "/F"], {
      stdio: "ignore",
      windowsHide: true,
    });
    if (!result.error && result.status === 0) return;
  } else {
    try {
      process.kill(-child.pid, signal);
      return;
    } catch {
      // Fall back to signalling the direct child if it already left its group.
    }
  }
  try {
    child.kill(signal);
  } catch {
    // The child may have exited between the signal and cleanup.
  }
}
function main() {
  const args = process.argv.slice(2);
  if (args.length === 0) args.push("--help");

  const rustBin = findRustToolchain();
  if (!rustBin) {
    console.error(
      "VStarStrap could not find a usable Rust toolchain (cargo and rustc).\n" +
      "Install Rust, add its toolchain bin directory to PATH, or set VSTARSTRAP_RUST_BIN " +
      "to that directory. See README.md under '开发与构建'.",
    );
    process.exitCode = 1;
    return;
  }

  const cliPath = path.join(projectRoot, "node_modules", "@tauri-apps", "cli", "tauri.js");
  if (!fs.existsSync(cliPath)) {
    console.error("Tauri CLI is missing. Run `npm ci` from the VStarStrap project directory first.");
    process.exitCode = 1;
    return;
  }

  const { env, mingwBin } = withProjectBuildTools(rustBin);

  const needsResources = args[0] === "build" || args[0] === "dev";
  const noBundle = args[0] === "build" && args.includes("--no-bundle");
  if (needsResources && !noBundle) {
    const prep = spawnSync(process.execPath, [path.join(scriptDir, "prepare-ffmpeg.js")], {
      cwd: projectRoot,
      env,
      stdio: "inherit",
      windowsHide: true,
    });
    if (prep.error || prep.status !== 0) {
      process.exitCode = prep.status ?? 1;
      return;
    }
  }

  console.log(`[vstarstrap] Rust toolchain: ${rustBin}`);
  if (mingwBin) console.log(`[vstarstrap] Windows GNU tools: ${mingwBin}`);

  const child = spawn(process.execPath, [cliPath, ...args], {
    cwd: projectRoot,
    env,
    stdio: "inherit",
    windowsHide: true,
    detached: !isWindows,
  });

  let requestedExitCode;
  const handleSignal = (signal) => {
    if (requestedExitCode !== undefined) return;
    requestedExitCode = signal === "SIGINT" ? 130 : 143;
    stopChildTree(child, signal);
  };
  process.on("SIGINT", () => handleSignal("SIGINT"));
  process.on("SIGTERM", () => handleSignal("SIGTERM"));

  child.on("error", (error) => {
    console.error(`[vstarstrap] Failed to start Tauri CLI: ${error.message}`);
    process.exitCode = 1;
  });
  child.on("exit", (code, signal) => {
    process.exitCode = requestedExitCode ?? code ?? (signal ? 1 : 0);
  });
}

try {
  main();
} catch (error) {
  console.error(`[vstarstrap] ${error instanceof Error ? error.message : String(error)}`);
  process.exitCode = 1;
}
