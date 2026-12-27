// Typed wrappers of the backup commands (src-tauri/src/commands/backups.rs).

import { invoke } from "@tauri-apps/api/core";
import { toCommandError } from "./api";

export interface BackupStatus {
  /** `null` until the user has chosen one: nothing is backed up. */
  folder: string | null;
  last_backup_at: string | null;
  same_volume: boolean;
  /** Error code of what is wrong with the backups. */
  problem: string | null;
}

const failed = (error: unknown): never => {
  throw toCommandError(error);
};

export const backups = {
  status: () => invoke<BackupStatus>("backup_status").catch(failed),
  setFolder: (folder: string) =>
    invoke<BackupStatus>("set_backup_folder", { folder }).catch(failed),
  backUpNow: () => invoke<BackupStatus>("back_up_now").catch(failed),
};
