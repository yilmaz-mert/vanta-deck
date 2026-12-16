/**
 * The environment `cargo` needs on Windows.
 *
 * If no MSVC developer environment is active (no VCINSTALLDIR), it locates a
 * Visual Studio install that actually has the x64 C++ toolset
 * (`vswhere -requires …VC.Tools.x86.x64`) and loads its `vcvars64.bat`. This
 * stops rustc from picking a newer-but-incomplete VS install (LNK1104:
 * msvcrt.lib).
 */
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join } from "node:path";

export function msvcEnv() {
  if (process.platform !== "win32" || process.env.VCINSTALLDIR) return process.env;

  const installerDir = join(process.env["ProgramFiles(x86)"] ?? "C:\\Program Files (x86)", "Microsoft Visual Studio", "Installer");
  const vswhere = join(installerDir, "vswhere.exe");
  if (!existsSync(vswhere)) {
    console.warn("[msvc] vswhere.exe not found; running without MSVC environment.");
    return process.env;
  }

  const installPath = execFileSync(
    vswhere,
    ["-latest", "-products", "*", "-requires", "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-property", "installationPath"],
    { encoding: "utf8" },
  ).trim();
  const vcvars = installPath && join(installPath, "VC", "Auxiliary", "Build", "vcvars64.bat");
  if (!vcvars || !existsSync(vcvars)) {
    console.warn("[msvc] No VS install with the x64 C++ toolset found; running without MSVC environment.");
    return process.env;
  }

  // vcvars64.bat calls vswhere from PATH; make it resolvable to avoid noise.
  const PATH = `${installerDir};${process.env.PATH ?? ""}`;
  const dump = execFileSync("cmd.exe", ["/d", "/s", "/c", `"call "${vcvars}" >nul 2>&1 && set"`], {
    encoding: "utf8",
    env: { ...process.env, PATH },
    windowsVerbatimArguments: true,
    maxBuffer: 16 * 1024 * 1024,
  });

  const env = {};
  for (const line of dump.split(/\r?\n/)) {
    const eq = line.indexOf("=", 1); // skip cmd's hidden "=C:=…" vars
    if (eq > 0) env[line.slice(0, eq)] = line.slice(eq + 1);
  }
  if (!env.VCINSTALLDIR) {
    console.warn("[msvc] vcvars64.bat did not set VCINSTALLDIR; running without MSVC environment.");
    return process.env;
  }
  console.error(`[msvc] ${installPath}`);
  return env;
}
