// Is there a newer release of a driver Vanta Deck pins?
//
//   node scripts/driver-watch.mjs            only says so
//   node scripts/driver-watch.mjs --issues   also opens an issue here, once per version
//
// It changes nothing else, on purpose: a driver runs with the highest rights
// and is taken over by hand, after it was tried on a real PC. Run once a week
// by .github/workflows/driver-watch.yml. The pins are read from where the app
// itself has them, so there is no second list to keep.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const RELEASE = /https:\/\/github\.com\/([\w.-]+\/[\w.-]+)\/releases\/download\/([^/"\s]+)\//;

/** `[{ repo, version, file }]` of what the two lock files pin. */
export function pins(pawnio, dpi) {
  const { setup, modules } = JSON.parse(pawnio);
  const archive = /ARCHIVE_URL: &str = "([^"]+)"/.exec(dpi)?.[1];
  const of = (url, file) => {
    const [, repo, version] = RELEASE.exec(url ?? "") ?? [];
    if (numbers(version) === null) throw new Error(`${file}: no release address`);
    return { repo, version, file };
  };
  return [
    of(setup.url, "src-tauri/crates/vanta-hw-service/pawnio.lock.json"),
    of(modules.url, "src-tauri/crates/vanta-hw-service/pawnio.lock.json"),
    of(archive, "src-tauri/src/modules/network/dpi/lock.rs"),
  ];
}

/** `v2.2.2` as `[2, 2, 2]`; `null` for a tag that is no plain version. */
export function numbers(tag) {
  return typeof tag === "string" && /^v?\d{1,6}(\.\d{1,6}){1,3}$/.test(tag) ? tag.replace("v", "").split(".").map(Number) : null;
}

export function isNewer(tag, than) {
  const [a, b] = [numbers(tag), numbers(than)];
  // A tag nobody expected is looked at by a person, not taken for "nothing new".
  if (a === null || b === null) throw new Error("a tag that is no version");
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    if ((a[i] ?? 0) !== (b[i] ?? 0)) return (a[i] ?? 0) > (b[i] ?? 0);
  }
  return false;
}

export function issue({ repo, version, file }, tag) {
  return {
    // Without the pinned version: moved in between, it would be a new title for old news.
    title: `${repo.split("/")[1]} ${tag} is out`,
    body: [
      `https://github.com/${repo}/releases/tag/${tag}`,
      "",
      `Vanta Deck pins ${version} in \`${file}\` and stays on it until that is changed by hand.`,
      "",
      "Before changing it: read the release notes, take the file and its SHA-256 from the official release, and try it on a real PC.",
      "",
      "Closing this issue without a change is fine: it is not opened again for this version.",
    ].join("\n"),
  };
}

async function github(path, body) {
  const token = process.env.GITHUB_TOKEN;
  const answer = await fetch(`https://api.github.com/${path}`, {
    method: body ? "POST" : "GET",
    headers: { Accept: "application/vnd.github+json", "User-Agent": "driver-watch", ...(token ? { Authorization: `Bearer ${token}` } : {}) },
    body: body ? JSON.stringify(body) : undefined,
    signal: AbortSignal.timeout(20_000),
  });
  if (!answer.ok) throw new Error(`${path.split("?")[0]}: ${answer.status}`);
  return answer.json();
}

async function main() {
  const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
  const here = process.env.GITHUB_REPOSITORY;
  const opens = process.argv.includes("--issues");
  if (opens && !here) throw new Error("--issues needs GITHUB_REPOSITORY and GITHUB_TOKEN");
  // Closed ones too: a version is told once. Only our own: nobody else's title keeps us quiet.
  const told = opens ? (await github(`repos/${here}/issues?state=all&creator=${encodeURIComponent("github-actions[bot]")}&per_page=100`)).map((one) => one.title) : [];
  for (const pin of pins(read("src-tauri/crates/vanta-hw-service/pawnio.lock.json"), read("src-tauri/src/modules/network/dpi/lock.rs"))) {
    try {
      const { tag_name: tag } = await github(`repos/${pin.repo}/releases/latest`);
      if (!isNewer(tag, pin.version)) {
        console.log(`${pin.repo}: ${pin.version} is the newest`);
        continue;
      }
      const news = issue(pin, tag);
      console.log(news.title);
      if (opens && !told.includes(news.title)) await github(`repos/${here}/issues`, news);
    } catch (error) {
      // The others are still looked at; the run ends red.
      console.error(`${pin.repo}: ${error.message}`);
      process.exitCode = 1;
    }
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) await main();
