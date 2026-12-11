"use client";

import { useEffect, useRef, useState } from "react";

type Corner = "top-left" | "top-right" | "bottom-left" | "bottom-right";
type ModeKey = "ranked" | "casual" | "tournaments" | "private";
type MenuTab = "dashboard" | "autosave" | "hud";

interface MatchEntry {
  id: number;
  mode: ModeKey;
  label: string;
  won: boolean;
  mmrDelta: number;
}

interface ActiveMatch {
  mode: ModeKey;
  label: string;
  arena: string;
  myScore: number;
  oppScore: number;
}

interface ToastState {
  title: string;
  detail: string;
  accent: "sky" | "emerald" | "amber";
}

const INITIAL_MATCHES: MatchEntry[] = [
  { id: 1, mode: "ranked", label: "Ranked 2v2", won: true, mmrDelta: 9 },
  { id: 2, mode: "ranked", label: "Ranked 2v2", won: true, mmrDelta: 10 },
  { id: 3, mode: "ranked", label: "Ranked 2v2", won: false, mmrDelta: -8 },
  { id: 4, mode: "private", label: "Private Match", won: true, mmrDelta: 0 },
  { id: 5, mode: "casual", label: "Casual 2v2", won: true, mmrDelta: 0 },
];

const CORNER_CLASSES: Record<Corner, string> = {
  "top-left": "top-4 left-4 items-start",
  "top-right": "top-4 right-4 items-end",
  "bottom-left": "bottom-4 left-4 items-start flex-col-reverse",
  "bottom-right": "bottom-4 right-4 items-end flex-col-reverse",
};

const CORNER_ORIGINS: Record<Corner, string> = {
  "top-left": "origin-top-left",
  "top-right": "origin-top-right",
  "bottom-left": "origin-bottom-left",
  "bottom-right": "origin-bottom-right",
};

const MODE_LABELS: { key: ModeKey; label: string }[] = [
  { key: "ranked", label: "Ranked" },
  { key: "casual", label: "Casual" },
  { key: "tournaments", label: "Tournaments" },
  { key: "private", label: "Private / Scrims" },
];

export default function OverlayPlayground({
  demoVideoUrl,
}: {
  demoVideoUrl: string | null;
}) {
  const [stageTab, setStageTab] = useState<"interactive" | "video">(
    demoVideoUrl ? "video" : "interactive",
  );
  const [menuOpen, setMenuOpen] = useState(false);
  const [menuTab, setMenuTab] = useState<MenuTab>("hud");
  const [corner, setCorner] = useState<Corner>("top-left");
  const [opacityPct, setOpacityPct] = useState(88);
  const [scalePct, setScalePct] = useState(100);
  const [showStatusBadge, setShowStatusBadge] = useState(true);
  const [showSessionHud, setShowSessionHud] = useState(true);
  const [syncMode, setSyncMode] = useState<"quiet" | "after">("quiet");
  const [scrimEnabled, setScrimEnabled] = useState(true);
  const [trackedModes, setTrackedModes] = useState<Record<ModeKey, boolean>>({
    ranked: true,
    casual: false,
    tournaments: false,
    private: true,
  });

  const [matches, setMatches] = useState<MatchEntry[]>(INITIAL_MATCHES);
  const [queuedCount, setQueuedCount] = useState(2);
  const [activeMatch, setActiveMatch] = useState<ActiveMatch | null>({
    mode: "ranked",
    label: "Ranked 2v2",
    arena: "DFH Stadium",
    myScore: 3,
    oppScore: 2,
  });
  const [toast, setToast] = useState<ToastState | null>(null);
  const toastTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const nextIdRef = useRef(100);

  const showToast = (next: ToastState) => {
    setToast(next);
    if (toastTimerRef.current) clearTimeout(toastTimerRef.current);
    toastTimerRef.current = setTimeout(() => setToast(null), 4200);
  };

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (stageTab !== "interactive") return;
      if (e.key === "F2") {
        e.preventDefault();
        setMenuOpen((prev) => !prev);
      } else if (e.key === "Escape") {
        setMenuOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      if (toastTimerRef.current) clearTimeout(toastTimerRef.current);
    };
  }, [stageTab]);

  const filteredMatches = matches.filter((m) => trackedModes[m.mode]);
  const wins = filteredMatches.filter((m) => m.won).length;
  const losses = filteredMatches.length - wins;
  const rankedDelta = matches
    .filter((m) => m.mode === "ranked")
    .reduce((acc, m) => acc + m.mmrDelta, 0);
  const currentMmr = 1450 + rankedDelta;

  const toggleMode = (key: ModeKey) => {
    setTrackedModes((prev) => ({ ...prev, [key]: !prev[key] }));
  };

  const startMatch = (mode: ModeKey, label: string, arena: string) => {
    setActiveMatch({ mode, label, arena, myScore: 0, oppScore: 0 });
    showToast({
      title: `${label.toUpperCase()} DETECTED`,
      detail: `Tracking live telemetry on ${arena} via TAStatsAPI`,
      accent: "sky",
    });
  };

  const finishMatch = (won: boolean, reason: string) => {
    const current = activeMatch ?? {
      mode: "ranked" as ModeKey,
      label: "Ranked 2v2",
      arena: "Mannfield",
      myScore: won ? 3 : 1,
      oppScore: won ? 1 : 3,
    };
    const finalMy = won ? Math.max(current.myScore, current.oppScore + 1) : current.myScore;
    const finalOpp = won ? current.oppScore : Math.max(current.oppScore, current.myScore + 1);
    const delta = current.mode === "ranked" ? (won ? 9 : -8) : 0;

    setMatches((prev) => [
      ...prev,
      {
        id: nextIdRef.current++,
        mode: current.mode,
        label: current.label,
        won,
        mmrDelta: delta,
      },
    ]);
    setQueuedCount((c) => c + 1);
    setActiveMatch(null);
    showToast({
      title: "REPLAY QUEUED FOR SAVE",
      detail: `${current.label} • ${current.arena} (${finalMy}-${finalOpp}) — ${reason}`,
      accent: reason.includes("Alt+F4") ? "amber" : "emerald",
    });
  };

  const hudBg = `rgba(16, 21, 31, ${(opacityPct / 100) * 0.96})`;
  const toastOnLeft = corner === "top-right" || corner === "bottom-right";

  return (
    <div id="demo" className="w-full">
      {/* Stage mode switcher */}
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        <div className="inline-flex rounded-xl border border-[#263248] bg-[#10151F] p-1">
          {demoVideoUrl ? (
            <button
              type="button"
              onClick={() => setStageTab("video")}
              className={`cursor-pointer rounded-lg px-3.5 py-1.5 text-xs font-semibold transition ${
                stageTab === "video"
                  ? "bg-sky-400/15 text-sky-300 ring-1 ring-sky-400/50"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              In-Game Video Demo
            </button>
          ) : null}
          <button
            type="button"
            onClick={() => setStageTab("interactive")}
            className={`cursor-pointer rounded-lg px-3.5 py-1.5 text-xs font-semibold transition ${
              stageTab === "interactive"
                ? "bg-sky-400/15 text-sky-300 ring-1 ring-sky-400/50"
                : "text-slate-400 hover:text-slate-200"
            }`}
          >
            Interactive HUD Sandbox
          </button>
          {!demoVideoUrl ? (
            <button
              type="button"
              onClick={() => setStageTab("video")}
              className={`cursor-pointer rounded-lg px-3.5 py-1.5 text-xs font-semibold transition ${
                stageTab === "video"
                  ? "bg-sky-400/15 text-sky-300 ring-1 ring-sky-400/50"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              Gameplay Demo Slot
            </button>
          ) : null}
        </div>

        {stageTab === "interactive" ? (
          <div className="flex items-center gap-2 text-xs text-slate-400">
            <span className="hidden sm:inline">
              Try pressing <kbd className="rounded border border-slate-700 bg-slate-900 px-1.5 py-0.5 font-mono-code text-[11px] text-sky-300">F2</kbd> or click:
            </span>
            <button
              type="button"
              onClick={() => setMenuOpen((o) => !o)}
              className="cursor-pointer rounded-lg border border-sky-400/40 bg-sky-400/10 px-3 py-1.5 font-semibold text-sky-300 transition hover:bg-sky-400/20"
            >
              {menuOpen ? "Close F2 Menu" : "Open F2 Menu"}
            </button>
          </div>
        ) : (
          <div className="flex items-center gap-2 text-xs text-slate-400">
            <span className="hidden sm:inline">Want to test the HUD controls?</span>
            <button
              type="button"
              onClick={() => setStageTab("interactive")}
              className="cursor-pointer rounded-lg border border-sky-400/40 bg-sky-400/10 px-3 py-1.5 font-semibold text-sky-300 transition hover:bg-sky-400/20"
            >
              Try Interactive Sandbox →
            </button>
          </div>
        )}
      </div>

      {/* Main 16:9 Showcase Frame */}
      {stageTab === "video" ? (
        <div className="relative aspect-video w-full overflow-hidden rounded-2xl border border-[#263248] bg-[#0C111A] shadow-2xl shadow-black/50">
          {demoVideoUrl ? (
            <video
              src={demoVideoUrl}
              aria-label="Deenoh's RL Overlay in-game demo"
              controls
              autoPlay
              loop
              muted
              playsInline
              preload="auto"
              className="h-full w-full object-cover"
            />
          ) : (
            <div className="flex h-full flex-col items-center justify-center bg-gradient-to-br from-[#0D1320] via-[#101829] to-[#0A101B] p-8 text-center">
              <div className="mb-4 flex h-14 w-14 items-center justify-center rounded-2xl border border-sky-400/30 bg-sky-400/10 text-sky-300">
                <svg className="h-7 w-7" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8">
                  <polygon points="6 4 20 12 6 20 6 4" />
                </svg>
              </div>
              <h3 className="text-lg font-semibold text-slate-100">
                Drop your Rocket League recording here
              </h3>
              <p className="mt-2 max-w-md text-sm text-slate-400">
                Record a 10–15 second clip showing the HUD pill, <code className="font-mono-code text-sky-300">F2</code> controls menu, and post-match toast, then save it as{" "}
                <code className="font-mono-code text-sky-300">web/public/demo.mp4</code> and push — this player switches on automatically.
              </p>
              <button
                type="button"
                onClick={() => setStageTab("interactive")}
                className="mt-5 cursor-pointer rounded-xl bg-sky-400 px-4 py-2 text-xs font-bold text-[#090E18] transition hover:bg-sky-300"
              >
                Try the Interactive HUD Sandbox Meanwhile
              </button>
            </div>
          )}
        </div>
      ) : (
        <div className="relative aspect-[16/10] w-full overflow-hidden rounded-2xl border border-[#263248] bg-[#0B1220] shadow-2xl shadow-black/60 sm:aspect-video">
          {/* Stylized Rocket League pitch backdrop */}
          <div
            className="pointer-events-none absolute inset-0"
            style={{
              background:
                "radial-gradient(circle at 50% 35%, rgba(56,189,248,0.16), transparent 55%), radial-gradient(circle at 18% 80%, rgba(37,99,235,0.18), transparent 45%), radial-gradient(circle at 82% 80%, rgba(249,115,22,0.15), transparent 45%), linear-gradient(180deg, #0A101D 0%, #0E172A 58%, #0C1A24 100%)",
            }}
          />
          {/* Subtle pitch perspective lines */}
          <svg
            className="pointer-events-none absolute inset-0 h-full w-full opacity-20"
            viewBox="0 0 1200 675"
            preserveAspectRatio="none"
          >
            <line x1="0" y1="420" x2="1200" y2="420" stroke="#38BDF8" strokeWidth="1" />
            <ellipse cx="600" cy="520" rx="220" ry="52" fill="none" stroke="#38BDF8" strokeWidth="1.2" />
            <line x1="600" y1="420" x2="600" y2="675" stroke="#38BDF8" strokeWidth="1" />
            <path d="M 180 675 L 360 420 M 1020 675 L 840 420" stroke="#38BDF8" strokeWidth="1" />
          </svg>

          {/* Subtle mock in-game scoreboard at top center */}
          <div className="pointer-events-none absolute top-3.5 left-1/2 flex -translate-x-1/2 items-center gap-2 rounded-lg border border-white/10 bg-black/50 px-3 py-1 backdrop-blur-sm">
            <span className="font-mono-code text-sm font-bold text-sky-400">
              {activeMatch ? activeMatch.myScore : 0}
            </span>
            <span className="rounded bg-white/10 px-2 py-0.5 font-mono-code text-xs font-semibold text-slate-200">
              {activeMatch ? "2:14" : "LOBBY"}
            </span>
            <span className="font-mono-code text-sm font-bold text-orange-400">
              {activeMatch ? activeMatch.oppScore : 0}
            </span>
          </div>

          {/* Live HUD Pills Container (exact dynamic stacking!) */}
          <div
            className={`pointer-events-none absolute z-10 flex flex-col gap-2.5 transition-all duration-200 ${CORNER_CLASSES[corner]} ${CORNER_ORIGINS[corner]}`}
            style={{ transform: `scale(${scalePct / 100})` }}
          >
            {showStatusBadge ? (
              <div
                className="rounded-[10px] border px-3.5 py-2 backdrop-blur-md transition-colors"
                style={{
                  backgroundColor: hudBg,
                  borderColor: activeMatch
                    ? `rgba(52, 211, 153, ${(opacityPct / 100) * 0.65})`
                    : `rgba(56, 189, 248, ${(opacityPct / 100) * 0.6})`,
                }}
              >
                <div className="flex items-center gap-2">
                  <span
                    className={`h-2 w-2 rounded-full ${
                      activeMatch ? "bg-emerald-400 shadow-[0_0_8px_#34d399]" : "bg-sky-400 shadow-[0_0_8px_#38bdf8]"
                    }`}
                  />
                  <span className="text-[12px] font-bold tracking-wide text-slate-100">
                    {activeMatch
                      ? `${activeMatch.label.toUpperCase()}  •  TRACKING`
                      : "AUTO-REPLAY ARMED"}
                  </span>
                </div>
                <div className="mt-0.5 text-[11px] text-slate-400">
                  {activeMatch
                    ? `Score ${activeMatch.myScore}-${activeMatch.oppScore}  •  F2 for menu`
                    : `${queuedCount} queued  •  F2 for menu`}
                </div>
              </div>
            ) : null}

            {showSessionHud ? (
              <div
                className="rounded-[10px] border px-3.5 py-2 backdrop-blur-md"
                style={{
                  backgroundColor: hudBg,
                  borderColor: `rgba(38, 50, 72, ${(opacityPct / 100) * 0.95})`,
                }}
              >
                <div className="flex items-center gap-1.5 text-[12px]">
                  <span className="text-[10.5px] font-bold tracking-wider text-slate-400">
                    SESSION
                  </span>
                  <span className="font-bold text-emerald-400">{wins}W</span>
                  <span className="text-slate-500">-</span>
                  <span className="font-bold text-rose-400">{losses}L</span>
                </div>
                <div className="mt-0.5 text-[11px] text-slate-200">
                  Ranked 2v2: {currentMmr}{" "}
                  <span
                    className={`font-semibold ${
                      rankedDelta > 0
                        ? "text-emerald-400"
                        : rankedDelta < 0
                          ? "text-rose-400"
                          : "text-slate-400"
                    }`}
                  >
                    ({rankedDelta > 0 ? `+${rankedDelta}` : rankedDelta})
                  </span>
                </div>
              </div>
            ) : null}
          </div>

          {/* Opposite-Corner Toast Notification */}
          {toast ? (
            <div
              className={`pointer-events-none absolute top-4 z-10 max-w-[270px] rounded-[10px] border px-3.5 py-2.5 backdrop-blur-md transition-all ${
                toastOnLeft ? "left-4" : "right-4"
              }`}
              style={{
                backgroundColor: "rgba(16, 21, 31, 0.94)",
                borderColor:
                  toast.accent === "emerald"
                    ? "#34D399"
                    : toast.accent === "amber"
                      ? "#F59E0B"
                      : "#38BDF8",
              }}
            >
              <div className="text-[11.5px] font-bold tracking-wide text-slate-100">
                {toast.title}
              </div>
              <div className="mt-0.5 text-[11px] text-slate-300">{toast.detail}</div>
            </div>
          ) : null}

          {/* In-Game F2 Midnight Slate Controls Menu Modal */}
          {menuOpen ? (
            <div className="absolute inset-0 z-20 flex items-center justify-center p-3 sm:p-6">
              <div className="flex h-[90%] w-full max-w-[600px] overflow-hidden rounded-2xl border border-sky-400/35 bg-[#10151F]/96 shadow-2xl shadow-black/80 backdrop-blur-md">
                {/* Left Sidebar */}
                <div className="flex w-[145px] shrink-0 flex-col border-r border-[#263248] bg-[#0C111A] p-3 sm:w-[165px]">
                  <div className="flex items-center gap-2">
                    <img
                      src="/icon.png"
                      alt="Logo"
                      className="h-7 w-7 rounded-md"
                    />
                    <div className="leading-tight">
                      <div className="text-[9.5px] font-bold tracking-wider text-sky-400">
                        DEENOH&apos;S
                      </div>
                      <div className="text-xs font-bold text-slate-100">RL Overlay</div>
                    </div>
                  </div>
                  <div className="mt-2 inline-flex w-fit items-center gap-1.5 rounded-full border border-emerald-400/40 bg-emerald-400/15 px-2 py-0.5 text-[10px] font-semibold text-emerald-300">
                    <span className="h-1.5 w-1.5 rounded-full bg-emerald-400" />
                    Connected
                  </div>
                  <div className="my-2.5 h-px bg-[#263248]" />
                  <div className="flex flex-col gap-1">
                    {(
                      [
                        { id: "dashboard", label: "Dashboard" },
                        { id: "autosave", label: "Auto-Save" },
                        { id: "hud", label: "HUD" },
                      ] as const
                    ).map((t) => (
                      <button
                        key={t.id}
                        type="button"
                        onClick={() => setMenuTab(t.id)}
                        className={`cursor-pointer rounded-lg px-2.5 py-1.5 text-left text-xs font-semibold transition ${
                          menuTab === t.id
                            ? "border border-sky-400/70 bg-sky-400/15 text-sky-300"
                            : "text-slate-400 hover:bg-slate-800/70 hover:text-slate-200"
                        }`}
                      >
                        {t.label}
                      </button>
                    ))}
                  </div>
                  <div className="mt-auto">
                    <button
                      type="button"
                      onClick={() => setMenuOpen(false)}
                      className="w-full cursor-pointer rounded-lg border border-[#263248] bg-[#1C2536] py-1.5 text-[11px] font-medium text-slate-200 hover:border-sky-400/60"
                    >
                      Close (F2)
                    </button>
                  </div>
                </div>

                {/* Right Pane */}
                <div className="flex min-w-0 flex-1 flex-col overflow-y-auto p-3.5 text-left">
                  <div className="mb-2.5 flex items-center justify-between">
                    <span className="text-xs font-bold text-slate-100">
                      {menuTab === "dashboard"
                        ? "Dashboard"
                        : menuTab === "autosave"
                          ? "Auto-Save & Scrims"
                          : "HUD & Session Modes"}
                    </span>
                    <button
                      type="button"
                      onClick={() => setMenuOpen(false)}
                      className="cursor-pointer rounded px-1.5 text-sm text-slate-400 hover:bg-slate-800 hover:text-white"
                      aria-label="Close overlay menu"
                    >
                      ×
                    </button>
                  </div>

                  {menuTab === "hud" ? (
                    <div className="space-y-2.5">
                      <div className="rounded-xl border border-[#263248] bg-[#171E2C] p-3">
                        <div className="text-[11px] font-semibold text-slate-200">
                          Corner & Scale
                        </div>
                        <div className="mt-2 grid grid-cols-2 gap-1.5">
                          {(
                            [
                              ["top-left", "Top Left"],
                              ["top-right", "Top Right"],
                              ["bottom-left", "Bottom Left"],
                              ["bottom-right", "Bottom Right"],
                            ] as const
                          ).map(([val, lbl]) => (
                            <button
                              key={val}
                              type="button"
                              onClick={() => setCorner(val)}
                              className={`cursor-pointer rounded-lg border px-2 py-1 text-[11px] font-medium transition ${
                                corner === val
                                  ? "border-sky-400 bg-sky-400/15 text-sky-300"
                                  : "border-[#263248] bg-[#10151F] text-slate-400 hover:text-slate-200"
                              }`}
                            >
                              {lbl}
                            </button>
                          ))}
                        </div>

                        <div className="mt-2.5 space-y-2 text-[11px] text-slate-300">
                          <label className="flex items-center justify-between gap-2">
                            <span>Opacity</span>
                            <input
                              type="range"
                              min={50}
                              max={100}
                              value={opacityPct}
                              onChange={(e) => setOpacityPct(Number(e.target.value))}
                              className="rl-slider w-28"
                            />
                            <span className="w-8 text-right font-mono-code text-sky-300">
                              {opacityPct}%
                            </span>
                          </label>
                          <label className="flex items-center justify-between gap-2">
                            <span>Scale</span>
                            <input
                              type="range"
                              min={70}
                              max={150}
                              value={scalePct}
                              onChange={(e) => setScalePct(Number(e.target.value))}
                              className="rl-slider w-28"
                            />
                            <span className="w-8 text-right font-mono-code text-sky-300">
                              {scalePct}%
                            </span>
                          </label>
                        </div>
                      </div>

                      <div className="rounded-xl border border-[#263248] bg-[#171E2C] p-3">
                        <div className="text-[11px] font-semibold text-slate-200">
                          Widgets & Session W-L Modes
                        </div>
                        <div className="mt-1.5 flex flex-wrap gap-3 text-[11px] text-slate-300">
                          <label className="flex cursor-pointer items-center gap-1.5">
                            <input
                              type="checkbox"
                              checked={showStatusBadge}
                              onChange={(e) => setShowStatusBadge(e.target.checked)}
                              className="accent-sky-400"
                            />
                            Auto-Replay Pill
                          </label>
                          <label className="flex cursor-pointer items-center gap-1.5">
                            <input
                              type="checkbox"
                              checked={showSessionHud}
                              onChange={(e) => setShowSessionHud(e.target.checked)}
                              className="accent-sky-400"
                            />
                            Session W-L Pill
                          </label>
                        </div>
                        <div className="mt-2 flex flex-wrap gap-1.5">
                          {MODE_LABELS.map((m) => (
                            <button
                              key={m.key}
                              type="button"
                              onClick={() => toggleMode(m.key)}
                              className={`cursor-pointer rounded-full border px-2.5 py-0.5 text-[10.5px] font-semibold transition ${
                                trackedModes[m.key]
                                  ? "border-sky-400 bg-sky-400/15 text-sky-300"
                                  : "border-[#263248] bg-[#10151F] text-slate-400"
                              }`}
                            >
                              {m.label}
                            </button>
                          ))}
                        </div>
                      </div>
                    </div>
                  ) : menuTab === "autosave" ? (
                    <div className="space-y-2.5">
                      <div className="rounded-xl border border-[#263248] bg-[#171E2C] p-3">
                        <div className="text-[11px] font-semibold text-slate-200">
                          Sync Timing
                        </div>
                        <div className="mt-2 flex flex-wrap gap-1.5">
                          <button
                            type="button"
                            onClick={() => setSyncMode("quiet")}
                            className={`cursor-pointer rounded-lg border px-2.5 py-1 text-[11px] font-semibold ${
                              syncMode === "quiet"
                                ? "border-sky-400 bg-sky-400/15 text-sky-300"
                                : "border-[#263248] text-slate-400"
                            }`}
                          >
                            Quiet on Exit (Recommended)
                          </button>
                          <button
                            type="button"
                            onClick={() => setSyncMode("after")}
                            className={`cursor-pointer rounded-lg border px-2.5 py-1 text-[11px] font-semibold ${
                              syncMode === "after"
                                ? "border-amber-400 bg-amber-400/15 text-amber-300"
                                : "border-[#263248] text-slate-400"
                            }`}
                          >
                            After Match (20s)
                          </button>
                        </div>
                        <p className="mt-1.5 text-[10.5px] text-slate-400">
                          {syncMode === "quiet"
                            ? "Zero Duplicate Login popups while playing. Live W-L still updates after every match."
                            : "Warning: PsyNet allows one active login per Epic account and prompts reconnect in-game."}
                        </p>
                      </div>
                      <div className="rounded-xl border border-[#263248] bg-[#171E2C] p-3">
                        <label className="flex cursor-pointer items-center gap-2 text-[11px] font-semibold text-slate-200">
                          <input
                            type="checkbox"
                            checked={scrimEnabled}
                            onChange={(e) => setScrimEnabled(e.target.checked)}
                            className="accent-sky-400"
                          />
                          Esports / Scrim Mode
                        </label>
                        <p className="mt-1 font-mono-code text-[10px] text-sky-300/90">
                          TAGame\Scrims\2026-12-10_vs_TeamX\19-45_Mannfield_3-2.replay
                        </p>
                      </div>
                    </div>
                  ) : (
                    <div className="space-y-2.5">
                      <div className="rounded-xl border border-[#263248] bg-[#171E2C] p-3">
                        <div className="flex items-center justify-between">
                          <span className="text-[11px] font-semibold text-slate-200">
                            Epic Account & Replay Sync
                          </span>
                          <span className="rounded-full border border-emerald-400/40 bg-emerald-400/15 px-2 py-0.5 text-[10px] font-semibold text-emerald-300">
                            Saved Epic Session
                          </span>
                        </div>
                        <div className="mt-2 flex gap-2">
                          <button
                            type="button"
                            onClick={() => {
                              setQueuedCount(0);
                              showToast({
                                title: "REPLAYS SAVED TO DEMOS",
                                detail: "Saved 2 new replay(s) to DemosEpic (0 duplicates).",
                                accent: "emerald",
                              });
                            }}
                            className="cursor-pointer rounded-lg bg-sky-400 px-3 py-1 text-[11px] font-bold text-[#090E18] hover:bg-sky-300"
                          >
                            Sync Now
                          </button>
                          <span className="self-center text-[10.5px] text-slate-400">
                            {queuedCount} match(es) queued
                          </span>
                        </div>
                      </div>
                      <div className="rounded-xl border border-[#263248] bg-[#171E2C] p-3">
                        <div className="text-[11px] font-semibold text-slate-200">
                          Current Session
                        </div>
                        <div className="mt-1 flex items-center gap-2 text-sm font-bold">
                          <span className="text-emerald-400">{wins}W</span>
                          <span className="text-slate-500">—</span>
                          <span className="text-rose-400">{losses}L</span>
                          <span className="text-xs font-normal text-slate-300">
                            Ranked 2v2 {currentMmr} ({rankedDelta >= 0 ? `+${rankedDelta}` : rankedDelta})
                          </span>
                        </div>
                      </div>
                    </div>
                  )}
                </div>
              </div>
            </div>
          ) : null}

          {/* Bottom-center interactive hint when menu is closed */}
          {!menuOpen ? (
            <div className="pointer-events-none absolute bottom-3 left-1/2 -translate-x-1/2 rounded-full border border-white/10 bg-black/55 px-3 py-1 text-[11px] text-slate-300 backdrop-blur-sm">
              Interactive Simulation — Press <span className="font-mono-code font-semibold text-sky-300">F2</span> or use the match controls below
            </div>
          ) : null}
        </div>
      )}

      {/* Quick Simulation Bar */}
      {stageTab === "interactive" ? (
        <div className="mt-3 flex flex-wrap items-center justify-between gap-2 rounded-xl border border-[#263248] bg-[#10151F] px-3.5 py-2.5">
          <span className="text-xs font-medium text-slate-400">Simulate live match events:</span>
          <div className="flex flex-wrap gap-1.5">
            <button
              type="button"
              onClick={() => startMatch("ranked", "Ranked 2v2", "DFH Stadium")}
              className="cursor-pointer rounded-lg border border-[#263248] bg-[#171E2C] px-2.5 py-1 text-xs font-medium text-slate-200 transition hover:border-sky-400/60"
            >
              Start Ranked 2v2
            </button>
            <button
              type="button"
              onClick={() => startMatch("private", "Private Match", "Mannfield")}
              className="cursor-pointer rounded-lg border border-[#263248] bg-[#171E2C] px-2.5 py-1 text-xs font-medium text-slate-200 transition hover:border-sky-400/60"
            >
              Start Private Scrim
            </button>
            <button
              type="button"
              onClick={() => finishMatch(true, "Match finished")}
              className="cursor-pointer rounded-lg border border-emerald-400/40 bg-emerald-400/10 px-2.5 py-1 text-xs font-semibold text-emerald-300 transition hover:bg-emerald-400/20"
            >
              Finish Win
            </button>
            <button
              type="button"
              onClick={() => finishMatch(false, "Left match early")}
              className="cursor-pointer rounded-lg border border-rose-400/40 bg-rose-400/10 px-2.5 py-1 text-xs font-semibold text-rose-300 transition hover:bg-rose-400/20"
            >
              Forfeit / Abandon
            </button>
            <button
              type="button"
              onClick={() => finishMatch(false, "Game closed mid-match (Alt+F4)")}
              className="cursor-pointer rounded-lg border border-amber-400/40 bg-amber-400/10 px-2.5 py-1 text-xs font-semibold text-amber-300 transition hover:bg-amber-400/20"
            >
              Rage Quit (Alt+F4)
            </button>
          </div>
        </div>
      ) : null}
    </div>
  );
}
