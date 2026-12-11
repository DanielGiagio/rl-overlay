import type { Metadata } from "next";
import { Inter, JetBrains_Mono } from "next/font/google";
import "./globals.css";

const inter = Inter({
  subsets: ["latin"],
  variable: "--font-inter",
  display: "swap",
});

const jetbrainsMono = JetBrains_Mono({
  subsets: ["latin"],
  variable: "--font-jetbrains-mono",
  display: "swap",
});

export const metadata: Metadata = {
  title: "Deenoh's RL Overlay — EAC-Safe Rocket League Auto-Replay Saver & HUD",
  description:
    "Lightweight native Windows Rust overlay for Rocket League. Auto-saves replays (including forfeits, abandons, and private scrims) with 0% idle CPU and zero DLL injection.",
  openGraph: {
    title: "Deenoh's RL Overlay — EAC-Safe Rocket League Overlay",
    description:
      "Native Rust external Rocket League overlay, automatic replay saver, scrim archiver, and live Session W-L & MMR HUD.",
    type: "website",
  },
};

export default function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode;
}>) {
  return (
    <html lang="en" className={`${inter.variable} ${jetbrainsMono.variable} dark`}>
      <body className="antialiased selection:bg-sky-400/25 selection:text-sky-200">
        {children}
      </body>
    </html>
  );
}
