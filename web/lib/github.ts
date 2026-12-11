import fs from "node:fs";
import path from "node:path";

export const GITHUB_REPO = "DanielGiagio/rl-overlay";
export const GITHUB_REPO_URL = `https://github.com/${GITHUB_REPO}`;
export const GITHUB_RELEASES_URL = `${GITHUB_REPO_URL}/releases`;

export interface ReleaseInfo {
  hasPublishedRelease: boolean;
  version: string;
  downloadUrl: string;
  releaseUrl: string;
  assetName: string;
  sizeLabel: string | null;
  downloadCount: number | null;
  publishedDate: string | null;
}

interface GitHubAsset {
  name: string;
  browser_download_url: string;
  size: number;
  download_count: number;
}

interface GitHubReleaseResponse {
  tag_name?: string;
  html_url?: string;
  published_at?: string;
  assets?: GitHubAsset[];
}

function formatBytes(bytes: number): string {
  if (bytes < 1024 * 1024) {
    return `${(bytes / 1024).toFixed(0)} KB`;
  }
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function hasLocalDemoVideo(): boolean {
  const mp4 = path.join(process.cwd(), "public", "demo.mp4");
  const webm = path.join(process.cwd(), "public", "demo.webm");
  return fs.existsSync(mp4) || fs.existsSync(webm);
}

export function getDemoVideoPath(): string | null {
  if (fs.existsSync(path.join(process.cwd(), "public", "demo.mp4"))) {
    return "/demo.mp4";
  }
  if (fs.existsSync(path.join(process.cwd(), "public", "demo.webm"))) {
    return "/demo.webm";
  }
  return null;
}

export async function fetchLatestRelease(): Promise<ReleaseInfo> {
  const fallback: ReleaseInfo = {
    hasPublishedRelease: false,
    version: "v1.0.0",
    downloadUrl: GITHUB_RELEASES_URL,
    releaseUrl: GITHUB_RELEASES_URL,
    assetName: "Deenohs-RL-Overlay.exe",
    sizeLabel: null,
    downloadCount: null,
    publishedDate: null,
  };

  try {
    const res = await fetch(
      `https://api.github.com/repos/${GITHUB_REPO}/releases/latest`,
      {
        headers: {
          Accept: "application/vnd.github+json",
          "User-Agent": "deenohs-rl-overlay-web",
        },
        next: { revalidate: 300 },
      },
    );

    if (!res.ok) {
      return fallback;
    }

    const data = (await res.json()) as GitHubReleaseResponse;
    const exeAsset = data.assets?.find((a) =>
      a.name.toLowerCase().endsWith(".exe"),
    );

    const publishedDate = data.published_at
      ? new Intl.DateTimeFormat("en-US", {
          month: "short",
          day: "numeric",
          year: "numeric",
        }).format(new Date(data.published_at))
      : null;

    return {
      hasPublishedRelease: Boolean(exeAsset),
      version: data.tag_name ?? fallback.version,
      downloadUrl: exeAsset?.browser_download_url ?? data.html_url ?? GITHUB_RELEASES_URL,
      releaseUrl: data.html_url ?? GITHUB_RELEASES_URL,
      assetName: exeAsset?.name ?? fallback.assetName,
      sizeLabel: exeAsset ? formatBytes(exeAsset.size) : null,
      downloadCount: exeAsset ? exeAsset.download_count : null,
      publishedDate,
    };
  } catch {
    return fallback;
  }
}
