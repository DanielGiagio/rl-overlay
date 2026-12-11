import ArchitectureExplorer from "@/components/ArchitectureExplorer";
import OverlayPlayground from "@/components/OverlayPlayground";
import {
  GITHUB_RELEASES_URL,
  GITHUB_REPO_URL,
  fetchLatestRelease,
  getDemoVideoPath,
} from "@/lib/github";

const FEATURES = [
  {
    title: "Saves Replays in Every Scenario",
    tag: "Auto-Replay",
    description:
      "Automatically pulls server replays for Competitive, Casual, Tournaments, and Private Matches — even if you forfeit, abandon, leave early, or Alt+F4 mid-game.",
  },
  {
    title: "Zero Duplicate Login Popups",
    tag: "Quiet on Exit",
    description:
      "Syncs automatically after Rocket League closes by default so PsyNet's single-session check never kicks you back to the menu, with GUID deduplication and pending-match retries.",
  },
  {
    title: "Customizable Session W–L & MMR HUD",
    tag: "Live Telemetry",
    description:
      "Pick one or multiple modes (Ranked, Casual, Tournaments, Private / Scrims) to track live. Updates immediately on match end, forfeits, and abandons — plus cumulative PsyNet MMR delta.",
  },
  {
    title: "Esports / Scrim Archiver",
    tag: "Private Matches",
    description:
      "Optionally saves extra human-readable copies of Private Matches and Custom Tournaments into date-and-opponent folders: 2026-12-10_vs_TeamX/19-45_Mannfield_3-2.replay.",
  },
  {
    title: "Audio-Safe In-Game Menu & Tray Mode",
    tag: "Native UX",
    description:
      "Press F2 (rebindable) inside Rocket League without stealing foreground focus or muting game audio, or open a standalone multi-monitor draggable window from the system tray.",
  },
  {
    title: "0% Idle CPU Native Rust",
    tag: "Potato-PC Ready",
    description:
      "No Chromium or Electron overhead. Strictly event-driven rendering over Win32 hooks and localhost TCP — single standalone executable with a per-session single-instance guard.",
  },
];

const DEEP_DIVE_CARDS = [
  {
    label: "WIN32 & DWM",
    title: "Transparent Click-Through Without White Flashes or Audio Cutoff",
    body: "Toggling winit's built-in MousePassthrough strips WS_EX_LAYERED and flashes white. Instead, rl-win32 toggles WS_EX_TRANSPARENT and WS_EX_NOACTIVATE directly with SWP_FRAMECHANGED while preserving WS_EX_LAYERED and subtracting 1px from viewport height to block DWM exclusive-fullscreen promotion.",
  },
  {
    label: "PSYNET PROTOCOL",
    title: "Patch-Resilient Self-Healing Auth & Match History",
    body: "Reads live build metadata from Rocket League's UTF-8/UTF-16LE Launch*.log (across Known Folders & OneDrive), derives the exact UTF-16LE CRC-32 BuildID, signs AuthPlayer/v2 with HMAC-SHA256, and queries Matches/GetMatchHistory v1 over an authenticated wss://*.psynet.gg WebSocket.",
  },
  {
    label: "STATS API STREAMING",
    title: "Zero-Polling Localhost TCP Telemetry & Team Resolution",
    body: "Connects to Rocket League's official TAStatsAPI socket (127.0.0.1:49123), frames concatenated and stringified JSON objects via JsonStreamSplitter, and resolves your local team via bLocalPlayer or Launch.log PrimaryId so scores always read My Team – Opponent.",
  },
  {
    label: "SECURITY & SAFETY",
    title: "Hardened Shell, Network, and Atomic Disk I/O",
    body: "Zero cmd.exe process spawning — uses Win32 ShellExecuteW with strict https://*.epicgames.com validation. Enforces wss://*.psynet.gg and 16 MB streamed HTTPS replay caps, sanitizes Windows reserved filenames and UNC paths, and writes every file atomically via .part -> rename.",
  },
];

const EAC_GUARANTEES = [
  "Zero DLL injection",
  "Zero DirectX / GPU hooks",
  "Zero OpenProcess / memory reads",
  "Zero synthetic input (SendInput)",
];

export default async function HomePage() {
  const [release, demoVideoUrl] = await Promise.all([
    fetchLatestRelease(),
    Promise.resolve(getDemoVideoPath()),
  ]);

  return (
    <div className="min-h-screen bg-[#090D14] text-slate-100">
      {/* Top Navbar */}
      <header className="sticky top-0 z-40 border-b border-[#263248]/70 bg-[#090D14]/85 backdrop-blur-md">
        <div className="mx-auto flex max-w-6xl items-center justify-between px-4 py-3.5 sm:px-6">
          <a href="#" className="flex items-center gap-2.5">
            <img
              src="/icon.png"
              alt="Deenoh's RL Overlay"
              className="h-8 w-8 rounded-lg shadow-sm"
            />
            <div className="leading-tight">
              <span className="block text-[10px] font-bold tracking-[0.14em] text-sky-400 uppercase">
                Deenoh&apos;s
              </span>
              <span className="block text-sm font-bold text-slate-100">
                RL Overlay
              </span>
            </div>
          </a>

          <nav className="hidden items-center gap-6 text-sm text-slate-300 md:flex">
            <a href="#demo" className="transition hover:text-sky-300">
              Live Demo
            </a>
            <a href="#features" className="transition hover:text-sky-300">
              Features
            </a>
            <a href="#architecture" className="transition hover:text-sky-300">
              Backend
            </a>
            <a href="#setup" className="transition hover:text-sky-300">
              Setup & FAQ
            </a>
          </nav>

          <div className="flex items-center gap-2.5">
            <a
              href={GITHUB_REPO_URL}
              target="_blank"
              rel="noreferrer"
              className="rounded-xl border border-[#263248] bg-[#10151F] px-3.5 py-2 text-xs font-semibold text-slate-200 transition hover:border-sky-400/60 hover:text-white"
            >
              GitHub
            </a>
            <a
              href={release.downloadUrl}
              className="rounded-xl bg-sky-400 px-3.5 py-2 text-xs font-bold text-[#090E18] shadow-[0_0_20px_rgba(56,189,248,0.25)] transition hover:bg-sky-300"
            >
              Download .exe
            </a>
          </div>
        </div>
      </header>

      <main>
        {/* Hero Section */}
        <section className="relative overflow-hidden border-b border-[#263248]/60 bg-grid-pattern">
          <div className="bg-stadium-glow">
            <div className="mx-auto max-w-6xl px-4 pt-14 pb-16 sm:px-6 sm:pt-20 sm:pb-20">
              <div className="mx-auto max-w-3xl text-center">
                <div className="inline-flex flex-wrap items-center justify-center gap-2 rounded-full border border-sky-400/30 bg-[#10151F]/90 px-3.5 py-1 text-xs font-medium text-sky-300">
                  <span className="h-2 w-2 rounded-full bg-emerald-400 shadow-[0_0_8px_#34d399]" />
                  <span>100% EAC-Safe</span>
                  <span className="text-slate-600">•</span>
                  <span>0% Idle CPU</span>
                  <span className="text-slate-600">•</span>
                  <span>Native Rust for Windows 10/11</span>
                </div>

                <h1 className="mt-6 text-4xl font-extrabold tracking-tight text-slate-50 sm:text-5xl lg:text-[54px] lg:leading-[1.08]">
                  Automatic Rocket League replays —{" "}
                  <span className="bg-gradient-to-r from-sky-300 via-sky-400 to-emerald-300 bg-clip-text text-transparent">
                    without touching game memory.
                  </span>
                </h1>

                <p className="mx-auto mt-5 max-w-2xl text-base leading-relaxed text-slate-300 sm:text-lg">
                  A strictly external Rust overlay and replay archiver built for
                  ranked grinders and esports scrims. Saves replays through
                  forfeits, abandons, and <code className="font-mono-code text-sky-300">Alt+F4</code>,
                  with a customizable live Session W–L &amp; MMR HUD.
                </p>

                {/* Download CTA Cluster */}
                <div className="mt-8 flex flex-col items-center justify-center gap-3 sm:flex-row">
                  <a
                    href={release.downloadUrl}
                    className="inline-flex w-full items-center justify-center gap-2.5 rounded-xl bg-sky-400 px-6 py-3.5 text-sm font-bold text-[#090E18] shadow-[0_0_30px_rgba(56,189,248,0.28)] transition hover:bg-sky-300 sm:w-auto"
                  >
                    <svg
                      className="h-4 w-4"
                      viewBox="0 0 24 24"
                      fill="none"
                      stroke="currentColor"
                      strokeWidth="2.4"
                    >
                      <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
                      <polyline points="7 10 12 15 17 10" />
                      <line x1="12" y1="15" x2="12" y2="3" />
                    </svg>
                    {release.hasPublishedRelease
                      ? `Download ${release.assetName} (${release.version})`
                      : "Download Latest Windows Release"}
                  </a>

                  <a
                    href={GITHUB_REPO_URL}
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex w-full items-center justify-center gap-2 rounded-xl border border-[#263248] bg-[#10151F] px-6 py-3.5 text-sm font-semibold text-slate-200 transition hover:border-sky-400/60 hover:text-white sm:w-auto"
                  >
                    View Source on GitHub
                  </a>
                </div>

                {/* Live release metadata + SmartScreen note */}
                <div className="mt-4 flex flex-wrap items-center justify-center gap-x-4 gap-y-1 text-xs text-slate-400">
                  <span>Standalone .exe — no installer required</span>
                  {release.sizeLabel ? <span>• {release.sizeLabel}</span> : null}
                  {release.publishedDate ? (
                    <span>• Released {release.publishedDate}</span>
                  ) : null}
                  {release.downloadCount !== null && release.downloadCount > 0 ? (
                    <span>• {release.downloadCount.toLocaleString()} downloads</span>
                  ) : null}
                  <a
                    href={GITHUB_RELEASES_URL}
                    target="_blank"
                    rel="noreferrer"
                    className="text-sky-400 hover:text-sky-300"
                  >
                    SHA-256 &amp; All Releases →
                  </a>
                </div>

                <details className="mx-auto mt-3 max-w-xl text-left">
                  <summary className="cursor-pointer text-center text-xs text-slate-500 transition hover:text-slate-300">
                    Why does Windows SmartScreen prompt on first launch?
                  </summary>
                  <p className="mt-2 rounded-xl border border-[#263248] bg-[#10151F]/90 p-3.5 text-xs leading-relaxed text-slate-300">
                    Independent open-source Windows binaries without a paid EV
                    code-signing certificate trigger Windows SmartScreen on
                    first run. Click <strong className="text-slate-100">More info → Run anyway</strong>,
                    verify the binary against <code className="font-mono-code text-sky-300">SHA256SUMS.txt</code> on
                    GitHub Releases, or compile directly from the open-source
                    Rust workspace below.
                  </p>
                </details>
              </div>

              {/* Interactive Overlay & Video Showcase */}
              <div className="mt-12">
                <OverlayPlayground demoVideoUrl={demoVideoUrl} />
              </div>

              {/* EAC Safety Strip */}
              <div className="mt-8 grid grid-cols-2 gap-2.5 sm:grid-cols-4">
                {EAC_GUARANTEES.map((item) => (
                  <div
                    key={item}
                    className="flex items-center justify-center gap-2 rounded-xl border border-emerald-400/20 bg-[#10151F]/80 px-3 py-2.5 text-xs font-medium text-emerald-200"
                  >
                    <span className="text-emerald-400">✓</span>
                    <span>{item}</span>
                  </div>
                ))}
              </div>
            </div>
          </div>
        </section>

        {/* Features Bento Grid */}
        <section id="features" className="mx-auto max-w-6xl px-4 py-20 sm:px-6">
          <div className="max-w-2xl">
            <span className="font-mono-code text-xs font-semibold tracking-wider text-sky-400 uppercase">
              Built for Players &amp; Scrims
            </span>
            <h2 className="mt-2 text-3xl font-bold tracking-tight text-slate-50 sm:text-4xl">
              Everything you need in-game — nothing running when you&apos;re not.
            </h2>
          </div>

          <div className="mt-10 grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
            {FEATURES.map((feat) => (
              <div
                key={feat.title}
                className="group rounded-2xl border border-[#263248] bg-[#10151F] p-6 transition hover:border-sky-400/45"
              >
                <span className="inline-block rounded-full border border-sky-400/30 bg-sky-400/10 px-2.5 py-0.5 font-mono-code text-[11px] font-semibold text-sky-300">
                  {feat.tag}
                </span>
                <h3 className="mt-3.5 text-base font-bold text-slate-100">
                  {feat.title}
                </h3>
                <p className="mt-2 text-sm leading-relaxed text-slate-400">
                  {feat.description}
                </p>
              </div>
            ))}
          </div>
        </section>

        {/* Backend & Systems Engineering */}
        <section
          id="architecture"
          className="border-y border-[#263248]/60 bg-[#0C111A]/65 py-20"
        >
          <div className="mx-auto max-w-6xl px-4 sm:px-6">
            <div className="max-w-2xl">
              <span className="font-mono-code text-xs font-semibold tracking-wider text-sky-400 uppercase">
                Under the Hood
              </span>
              <h2 className="mt-2 text-3xl font-bold tracking-tight text-slate-50 sm:text-4xl">
                Systems engineering built around strict anti-cheat &amp; OS constraints.
              </h2>
              <p className="mt-3 text-sm leading-relaxed text-slate-400 sm:text-base">
                Every crate has one clear boundary: Win32 hooks never leak into
                domain logic, PsyNet networking is self-healing across patches,
                and the overlay UI stays asleep until an event fires.
              </p>
            </div>

            <div className="mt-10">
              <ArchitectureExplorer repoUrl={GITHUB_REPO_URL} />
            </div>

            <div className="mt-6 grid gap-4 md:grid-cols-2">
              {DEEP_DIVE_CARDS.map((card) => (
                <div
                  key={card.title}
                  className="rounded-2xl border border-[#263248] bg-[#10151F] p-6"
                >
                  <span className="font-mono-code text-[11px] font-semibold tracking-wider text-sky-400 uppercase">
                    {card.label}
                  </span>
                  <h3 className="mt-2 text-base font-bold text-slate-100">
                    {card.title}
                  </h3>
                  <p className="mt-2 text-sm leading-relaxed text-slate-400">
                    {card.body}
                  </p>
                </div>
              ))}
            </div>
          </div>
        </section>

        {/* Setup & FAQ */}
        <section id="setup" className="mx-auto max-w-6xl px-4 py-20 sm:px-6">
          <div className="grid gap-8 lg:grid-cols-2">
            {/* 2-Step Quick Setup */}
            <div className="rounded-2xl border border-[#263248] bg-[#10151F] p-6 sm:p-8">
              <span className="font-mono-code text-xs font-semibold tracking-wider text-sky-400 uppercase">
                2-Step Onboarding
              </span>
              <h2 className="mt-2 text-2xl font-bold text-slate-100">
                Up and running in 60 seconds
              </h2>
              <ol className="mt-6 space-y-5">
                <li className="flex gap-3.5">
                  <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full border border-sky-400/50 bg-sky-400/15 font-mono-code text-xs font-bold text-sky-300">
                    1
                  </span>
                  <div>
                    <h3 className="text-sm font-bold text-slate-100">
                      Link your Epic account once
                    </h3>
                    <p className="mt-1 text-sm text-slate-400">
                      Run <code className="font-mono-code text-sky-300">Deenohs_Overlay.exe</code>,
                      click the system tray icon (or press <code className="font-mono-code text-sky-300">F2</code> in-game),
                      and complete the browser device-code sign-in. Your EOS
                      refresh session persists across restarts.
                    </p>
                  </div>
                </li>
                <li className="flex gap-3.5">
                  <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full border border-sky-400/50 bg-sky-400/15 font-mono-code text-xs font-bold text-sky-300">
                    2
                  </span>
                  <div>
                    <h3 className="text-sm font-bold text-slate-100">
                      Click Enable Auto-Setup
                    </h3>
                    <p className="mt-1 text-sm text-slate-400">
                      Automatically writes Rocket League&apos;s built-in{" "}
                      <code className="font-mono-code text-sky-300">TAStatsAPI.ini</code>{" "}
                      in your Documents folder. Restart Rocket League once and
                      every match is tracked automatically.
                    </p>
                  </div>
                </li>
              </ol>

              <div className="mt-6 rounded-xl border border-[#263248] bg-[#0C111A] p-4">
                <div className="font-mono-code text-[11px] font-semibold text-slate-400 uppercase">
                  Or build from source (Windows + Rust MSVC)
                </div>
                <pre className="mt-2 overflow-x-auto font-mono-code text-xs leading-relaxed text-sky-300">
{`git clone ${GITHUB_REPO_URL}.git
cd rl-overlay
cargo build --release -p deenohs-overlay`}
                </pre>
              </div>
            </div>

            {/* Key FAQ */}
            <div className="space-y-4">
              <div className="rounded-2xl border border-[#263248] bg-[#10151F] p-6">
                <h3 className="text-sm font-bold text-slate-100">
                  Does it work in Exclusive Fullscreen?
                </h3>
                <p className="mt-2 text-sm leading-relaxed text-slate-400">
                  Because the overlay is 100% external (never hooks DirectX),
                  Windows DWM renders the visual HUD pills over Rocket League in{" "}
                  <strong className="text-slate-200">Borderless Windowed</strong>{" "}
                  mode. If you play in Exclusive Fullscreen, background match
                  detection and automatic PsyNet replay saving still run 100%
                  normally.
                </p>
              </div>
              <div className="rounded-2xl border border-[#263248] bg-[#10151F] p-6">
                <h3 className="text-sm font-bold text-slate-100">
                  Does it support both Steam and Epic versions of Rocket League?
                </h3>
                <p className="mt-2 text-sm leading-relaxed text-slate-400">
                  Yes! Rocket League reads <code className="font-mono-code text-sky-300">DemosEpic</code> on
                  both Steam and Epic, so the overlay defaults to writing there
                  once (avoiding duplicate replays in-game) while keeping{" "}
                  <code className="font-mono-code text-sky-300">Demos</code>{" "}
                  available as an optional toggle. Steam Primary IDs are
                  auto-detected from <code className="font-mono-code text-sky-300">Launch.log</code>.
                </p>
              </div>
              <div className="rounded-2xl border border-[#263248] bg-[#10151F] p-6">
                <h3 className="text-sm font-bold text-slate-100">
                  Why default to &quot;Quiet on Exit&quot; sync?
                </h3>
                <p className="mt-2 text-sm leading-relaxed text-slate-400">
                  PsyNet only allows one active PerCon session per Epic account.
                  Syncing while Rocket League is open causes RL to show a
                  &quot;Duplicate Login Detected&quot; reconnect popup. Quiet on
                  Exit tracks your live Session W–L locally during matches and
                  downloads every queued replay automatically the moment you
                  close Rocket League.
                </p>
              </div>
            </div>
          </div>
        </section>
      </main>

      {/* Footer */}
      <footer className="border-t border-[#263248]/70 bg-[#0C111A]">
        <div className="mx-auto flex max-w-6xl flex-col items-center justify-between gap-4 px-4 py-8 text-xs text-slate-400 sm:flex-row sm:px-6">
          <div className="flex items-center gap-2.5">
            <img src="/icon.png" alt="" className="h-5 w-5 rounded" />
            <span>
              Built in Rust by{" "}
              <a
                href="https://github.com/DanielGiagio"
                target="_blank"
                rel="noreferrer"
                className="font-semibold text-slate-200 hover:text-sky-300"
              >
                Daniel Giagio (Deenoh)
              </a>
            </span>
          </div>
          <div className="flex items-center gap-5">
            <a
              href={GITHUB_REPO_URL}
              target="_blank"
              rel="noreferrer"
              className="hover:text-sky-300"
            >
              Source Code
            </a>
            <a
              href={GITHUB_RELEASES_URL}
              target="_blank"
              rel="noreferrer"
              className="hover:text-sky-300"
            >
              Releases
            </a>
            <a
              href={`${GITHUB_REPO_URL}/issues`}
              target="_blank"
              rel="noreferrer"
              className="hover:text-sky-300"
            >
              Report an Issue
            </a>
          </div>
        </div>
      </footer>
    </div>
  );
}
