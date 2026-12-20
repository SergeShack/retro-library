/**
 * Apps that Android may mark as games but that are not games themselves.
 * A name covers the package itself and everything under it: "com.retroarch" is also "com.retroarch.aarch64".
 */
const KNOWN: Record<"emulator" | "launcher" | "streaming", string[]> = {
  emulator: [
    "com.retroarch", "com.swordfish.lemuroid", "org.ppsspp", "com.dsemu.drastic", "me.magnum.melonds", "com.hydra.noods",
    "io.github.lime3ds", "io.github.azahar_emu", "io.github.rfandango.azahar", "org.citra", "org.citra_emu",
    "org.dolphinemu", "info.cemu", "skyline.emu", "org.yuzu", "dev.eden", "org.citron", "org.sudachi", "org.torzu",
    "com.github.stenzek.duckstation", "com.epsxe.ePSXe", "xyz.aethersx2", "com.virtualapplications.play", "org.vita3k",
    "io.recompiled.redream", "com.flycast", "com.rfandango.haku_x", "org.mupen64plusae", "com.seleuco",
    "com.fastemulator", "com.johnemulators", "it.dbtecno", "com.explusalpha", "com.nostalgiaemulators",
    "org.scummvm", "com.winlator", "com.eltechs", "com.termux", "app.gamenative",
  ],
  launcher: [
    "com.retrohrai.launcher", "com.retroid", "rip.moth.cocoonshell", "org.pegasus_frontend", "com.magneticchen.daijishou",
    "org.es_de", "com.radikal.gamelauncher",
  ],
  streaming: [
    "com.limelight", "com.valvesoftware.steamlink", "com.metallic.chiaki", "com.playstation.remoteplay",
    "com.microsoft.xcloud", "com.microsoft.xboxone.smartglass", "com.nvidia.geforcenow",
  ],
};

/** What a known app is if it is not a game, e.g. "emulator"; null for everything else. */
export function notAGame(pkg: string): string | null {
  for (const [kind, names] of Object.entries(KNOWN)) {
    if (names.some((n) => pkg === n || pkg.startsWith(n + "."))) return kind;
  }
  return null;
}
