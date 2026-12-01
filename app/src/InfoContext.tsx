import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { FALLBACK_INFO, tildePath, type AppInfo } from "./appInfo";

const Ctx = createContext<AppInfo>(FALLBACK_INFO);

/** Loads what the backend knows about this computer once, and shares it with every component. */
export function InfoProvider({ children }: { children: ReactNode }) {
  const [info, setInfo] = useState<AppInfo>(FALLBACK_INFO);
  useEffect(() => {
    invoke<AppInfo>("app_info").then(setInfo).catch(() => {});
  }, []);
  return <Ctx.Provider value={info}>{children}</Ctx.Provider>;
}

export const useInfo = () => useContext(Ctx);

/** `short(path)` for the current computer: the home folder becomes ~ on macOS and Windows. */
export function useShort() {
  const { home } = useInfo();
  return (p: string) => tildePath(p, home);
}

/** The archive folder as the user should read it, e.g. ~/NEXUS_Archive or ~\\NEXUS_Archive. */
export function useArchiveLabel() {
  const { home, archive_dir } = useInfo();
  return tildePath(archive_dir, home);
}
