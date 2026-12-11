// Shared TypeScript types between the Rust backend and the Vue frontend.
// These mirror the structs defined in src-tauri/src/lib.rs.

export type ShareKind = 'file' | 'folder';

export interface ShareSession {
  id: string;
  /** Human-facing unique card number (UUID v4), shown on the card and in history. */
  number: string;
  name: string;
  path: string;
  kind: ShareKind;
  size: number;
  total_bytes: number;
  created_at: number;
}

export interface SiteSession extends ShareSession {
  port: number;
}

export type ReceiveEncryption = 'none' | 'common' | 'custom';

export interface ReceiveSession {
  id: string;
  name: string;
  extensions: readonly string[];
  encryption: ReceiveEncryption;
  custom_password: string | null;
  created_at: number;
  received_count: number;
  received_bytes: number;
}

export interface AccessRecord {
  id: string;
  share_id: string;
  share_name: string;
  path: string;
  bytes: number;
  timestamp: number;
  peer: string;
  user_agent: string | null;
  status: string;
  kind: string;
}

export interface InitialState {
  local_ip: string;
  hostname: string;
  port: number;
  save_dir: string;
  base_dir: string;
  shares: ShareSession[];
  sites: SiteSession[];
  receivers: ReceiveSession[];
  receive_dir: string;
  share_port: number | null;
  site_port: number | null;
  fast_port: number | null;
  ngrok_authtoken: string | null;
  receive_common_password: string | null;
  history: AccessRecord[];
}

export type Tab = 'shares' | 'sites' | 'receive' | 'fast' | 'history' | 'settings';

export interface FastPeer {
  name: string;
  address: string;
}

export interface FastProgressEvent {
  transfer_id: string;
  phase: string;
  file: string;
  sent_bytes: number;
  total_bytes: number;
  file_sent_bytes: number;
  file_total_bytes: number;
  source_kind: string;
  speed_bps: number;
}

export interface FastReceivedEvent {
  transfer_id: string;
  sender: string;
  files: string[];
  directory: string;
  folder: boolean;
}

export interface FastReceivedFile {
  path: string;
  directory: string;
  root: string;
  relative_path: string;
  size: number;
  source_kind: string;
}

export interface FastSentRecord {
  id: string;
  kind: 'file' | 'folder';
  path: string;
  time: number;
  status: 'sending' | 'success' | 'failed';
}

// Result of Tauri's drag-drop event when enabled. On Linux/Windows the
// dropped File objects expose a path property pointing at the real path.
export interface DroppedFile {
  name: string;
  path: string;
}

// Result of `check_paths` and `read_file_meta` on the Rust side.
export interface PathCheck {
  path: string;
  valid: boolean;
  exists: boolean;
  is_dir: boolean;
  is_file: boolean;
  size: number;
  basename: string;
}
