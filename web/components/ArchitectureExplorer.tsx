"use client";

import { useState } from "react";

interface CrateSpec {
  id: string;
  name: string;
  role: string;
  deps: string;
  summary: string;
  highlights: string[];
  path: string;
}

const CRATES: CrateSpec[] = [
  {
    id: "rl-core",
    name: "rl-core",
    role: "Pure Domain Logic",
    deps: "Zero Win32, UI, or network dependencies",
    summary:
      "Houses shared match state, playlist classification across Competitive/Casual/Tournaments/Private/Offline, dynamic SessionTracker filtering, and atomic settings.json persistence.",
    highlights: [
      "Filters Session W-L dynamically across modes without dropping earlier session matches",
      "Atomic .part -> rename persistence with backwards-compatible serde defaults",
      "Discovers Windows Known Folder + OneDrive TAGame paths with newest Launch.log tie-breaking",
    ],
    path: "crates/rl-core/src/lib.rs",
  },
  {
    id: "rl-win32",
    name: "rl-win32",
    role: "OS Hooks & Transparency",
    deps: "windows 0.62, rl-core",
    summary:
      "Tracks Rocket League's HWND strictly out-of-process, manages click-through transparency without white flashes or audio cutoffs, hosts the native system tray icon, and replaces shell spawning with ShellExecuteW.",
    highlights: [
      "SetWinEventHook(WINEVENT_OUTOFCONTEXT) — zero polling loops, zero OpenProcess",
      "WS_EX_LAYERED + WS_EX_NOACTIVATE keeps RL focused so F2 never cuts game audio",
      "Named Windows single-instance mutex + hotkey rollback + ShellExecuteW allowlist",
    ],
    path: "crates/rl-win32/src/lib.rs",
  },
  {
    id: "rl-stats",
    name: "rl-stats",
    role: "Telemetry & Team Detection",
    deps: "tokio, serde_json, rl-core",
    summary:
      "Connects to Rocket League's official localhost TAStatsAPI TCP stream (127.0.0.1:49123), splits concatenated JSON frames, resolves the local player's team, and auto-configures TAStatsAPI.ini.",
    highlights: [
      "JsonStreamSplitter handles concatenated & stringified JSON across arbitrary TCP chunks",
      "Detects local team from bLocalPlayer, Launch.log PrimaryId, or live camera target",
      "Refreshes PrimaryId automatically when Rocket League connects for the first time",
    ],
    path: "crates/rl-stats/src/parser.rs",
  },
  {
    id: "rl-psynet",
    name: "rl-psynet",
    role: "Auth, PsyNet RPC & Storage",
    deps: "reqwest (rustls), tokio-tungstenite, hmac, sha2, rlru",
    summary:
      "Handles Epic EOS device-code OAuth, self-healing PsyNet HTTPS + WebSocket match history retrieval, streamed replay downloads, and crash-safe DemosEpic + Scrim archiving.",
    highlights: [
      "Parses UTF-8 / UTF-16LE Launch*.log and computes Rocket League's exact CRC-32 BuildID",
      "Enforces wss://*.psynet.gg, HTTPS replay downloads with 16 MB cap, and strict pin validation",
      "Non-blocking background login task, 10-min LoginBanned cooldown, and tied-forfeit MMR inference",
    ],
    path: "crates/rl-psynet/src/client.rs",
  },
  {
    id: "deenohs-overlay",
    name: "deenohs-overlay",
    role: "Native Overlay Shell",
    deps: "eframe 0.37, egui, tokio",
    summary:
      "Brings everything together in a single standalone Windows executable with a modular OverlayWidget trait, Midnight Slate theme, event-driven repainting, and standalone multi-monitor tray window mode.",
    highlights: [
      "0% idle CPU — calls ctx.request_repaint() strictly on events or toast expiration",
      "1px height subtraction prevents DWM fullscreen promotion on borderless monitors",
      "Dual UX: in-game F2 overlay (no focus steal) + normal-Z-order draggable tray window",
    ],
    path: "crates/deenohs-overlay/src/main.rs",
  },
];

export default function ArchitectureExplorer({
  repoUrl,
}: {
  repoUrl: string;
}) {
  const [selectedId, setSelectedId] = useState<string>("rl-psynet");
  const active = CRATES.find((c) => c.id === selectedId) ?? CRATES[0];

  return (
    <div className="rounded-2xl border border-[#263248] bg-[#10151F] p-5 sm:p-6">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <span className="font-mono-code text-xs font-semibold tracking-wider text-sky-400 uppercase">
            5-Crate Modular Rust Workspace
          </span>
          <h3 className="mt-1 text-lg font-bold text-slate-100">
            Click any crate to inspect its boundary & internals
          </h3>
        </div>
        <span className="rounded-full border border-emerald-400/35 bg-emerald-400/10 px-3 py-1 font-mono-code text-[11px] font-semibold text-emerald-300">
          Zero DLL Injection • External Only
        </span>
      </div>

      {/* Crate Selector Strip */}
      <div className="mt-5 grid grid-cols-2 gap-2.5 sm:grid-cols-5">
        {CRATES.map((crate) => {
          const isSelected = crate.id === selectedId;
          return (
            <button
              key={crate.id}
              type="button"
              onClick={() => setSelectedId(crate.id)}
              className={`cursor-pointer rounded-xl border p-3 text-left transition ${
                isSelected
                  ? "border-sky-400 bg-sky-400/12 shadow-[0_0_24px_rgba(56,189,248,0.12)]"
                  : "border-[#263248] bg-[#171E2C] hover:border-slate-500"
              }`}
            >
              <div className="font-mono-code text-xs font-bold text-sky-300">
                {crate.name}
              </div>
              <div className="mt-0.5 text-[11px] font-medium text-slate-300">
                {crate.role}
              </div>
            </button>
          );
        })}
      </div>

      {/* Active Crate Detail Card */}
      <div className="mt-4 rounded-xl border border-[#263248] bg-[#0C111A] p-4 sm:p-5">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <div className="flex items-center gap-2.5">
            <span className="font-mono-code text-base font-bold text-slate-100">
              {active.name}
            </span>
            <span className="rounded-md border border-[#263248] bg-[#171E2C] px-2 py-0.5 font-mono-code text-[11px] text-slate-400">
              {active.deps}
            </span>
          </div>
          <a
            href={`${repoUrl}/blob/main/${active.path}`}
            target="_blank"
            rel="noreferrer"
            className="font-mono-code text-xs font-medium text-sky-400 hover:text-sky-300"
          >
            View {active.path} →
          </a>
        </div>

        <p className="mt-2.5 text-sm leading-relaxed text-slate-300">
          {active.summary}
        </p>

        <ul className="mt-3.5 grid gap-2 sm:grid-cols-3">
          {active.highlights.map((item) => (
            <li
              key={item}
              className="rounded-lg border border-[#263248]/80 bg-[#141B29] p-3 text-xs leading-relaxed text-slate-300"
            >
              <span className="mr-1.5 text-sky-400">▸</span>
              {item}
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}
