use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use quinn::crypto::rustls::QuicClientConfig;
use quinn::{Connection, Endpoint, RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::state::AppState;

pub const DEFAULT_FAST_PORT: u16 = 5443;
const DISCOVERY_PORT_OFFSET: u16 = 1;
const CHUNK_SIZE: u64 = 4 * 1024 * 1024;
const MAX_PARALLEL_STREAMS: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FastFile {
    pub id: Uuid,
    pub relative_path: String,
    pub size: u64,
    pub sha256_hex: String,
    pub chunk_size: u64,
    pub chunk_count: u64,
    #[serde(default = "default_source_kind")]
    pub source_kind: String,
}

fn default_source_kind() -> String {
    "file".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FastManifest {
    pub protocol_version: u16,
    pub transfer_id: Uuid,
    pub sender: String,
    pub files: Vec<FastFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
enum ControlMessage {
    Hello { device: String },
    Manifest(FastManifest),
    Accept { transfer_id: Uuid },
    Reject { reason: String },
    Complete { transfer_id: Uuid },
    Error { transfer_id: Uuid, message: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ChunkHeader {
    pub transfer_id: Uuid,
    pub file_id: Uuid,
    pub chunk_index: u64,
    pub offset: u64,
    pub len: u32,
    pub sha256: Vec<u8>,
}

#[derive(Clone, Serialize)]
pub struct FastProgressEvent {
    pub transfer_id: Uuid,
    pub phase: String,
    pub file: String,
    pub sent_bytes: u64,
    pub total_bytes: u64,
    pub file_sent_bytes: u64,
    pub file_total_bytes: u64,
    pub source_kind: String,
    pub speed_bps: u64,
}

#[derive(Clone, Serialize)]
pub struct FastReceivedEvent {
    pub transfer_id: Uuid,
    pub sender: String,
    pub files: Vec<String>,
    pub directory: String,
    pub folder: bool,
}

#[derive(Clone, Serialize)]
pub struct FastReceivedFile {
    pub path: String,
    pub directory: String,
    pub root: String,
    pub relative_path: String,
    pub size: u64,
    pub source_kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FastSentRecord {
    pub id: String,
    pub kind: String,
    pub path: String,
    pub time: u64,
    #[serde(default = "default_sent_status")]
    pub status: String,
}

fn default_sent_status() -> String {
    "success".to_string()
}

#[derive(Clone, Serialize)]
pub struct FastPeer {
    pub name: String,
    pub address: String,
}

struct FastService {
    port: u16,
    shutdown: Arc<AtomicBool>,
    endpoint: Endpoint,
    task: tokio::task::JoinHandle<()>,
    discovery_task: tokio::task::JoinHandle<()>,
}

static FAST_SERVICE: std::sync::OnceLock<Mutex<Option<FastService>>> = std::sync::OnceLock::new();

fn service_lock() -> &'static Mutex<Option<FastService>> {
    FAST_SERVICE.get_or_init(|| Mutex::new(None))
}

pub fn fast_service_port() -> Option<u16> {
    service_lock().lock().unwrap().as_ref().map(|s| s.port)
}

pub async fn start_service<R: Runtime>(app: AppHandle<R>, port: u16) -> Result<u16, String> {
    let mut guard = service_lock().lock().unwrap();
    if let Some(service) = guard.as_ref() {
        return Ok(service.port);
    }

    let server_config = make_server_config()?;
    let bind = format!("0.0.0.0:{port}")
        .parse::<SocketAddr>()
        .map_err(|e| format!("高速端口无效: {e}"))?;
    let endpoint =
        Endpoint::server(server_config, bind).map_err(|e| format!("高速服务启动失败: {e}"))?;
    let bound = endpoint
        .local_addr()
        .map_err(|e| format!("获取高速端口失败: {e}"))?
        .port();

    let shutdown = Arc::new(AtomicBool::new(false));
    let accept_shutdown = shutdown.clone();
    let accept_app = app.clone();
    let task = tokio::spawn(accept_loop(endpoint.clone(), accept_shutdown, accept_app));
    let discovery_task = tokio::spawn(discovery_loop(bound, shutdown.clone()));

    guard.replace(FastService {
        port: bound,
        shutdown,
        endpoint,
        task,
        discovery_task,
    });
    Ok(bound)
}

pub async fn stop_service() -> Result<(), String> {
    let mut guard = service_lock().lock().unwrap();
    if let Some(service) = guard.take() {
        service.shutdown.store(true, Ordering::Relaxed);
        let _ = service.endpoint.close(0u32.into(), b"stopped");
        service.task.abort();
        service.discovery_task.abort();
    }
    Ok(())
}

async fn accept_loop<R: Runtime>(endpoint: Endpoint, shutdown: Arc<AtomicBool>, app: AppHandle<R>) {
    while !shutdown.load(Ordering::Relaxed) {
        let Some(incoming) = endpoint.accept().await else {
            break;
        };
        let app = app.clone();
        let shutdown = shutdown.clone();
        tokio::spawn(async move {
            if shutdown.load(Ordering::Relaxed) {
                return;
            }
            match incoming.await {
                Ok(conn) => {
                    if let Err(err) = handle_connection(conn, &app).await {
                        eprintln!("[fast] transfer error: {err}");
                    }
                }
                Err(err) => {
                    eprintln!("[fast] incoming connection failed: {err}");
                }
            }
        });
    }
}

fn make_server_config() -> Result<quinn::ServerConfig, String> {
    ensure_crypto_provider();
    let certified = rcgen::generate_simple_self_signed(vec!["rv-netshare.local".to_string()])
        .map_err(|e| format!("生成 QUIC 证书失败: {e}"))?;
    let cert = rustls::pki_types::CertificateDer::from(certified.cert.der().to_vec());
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(certified.key_pair.serialize_der());
    quinn::ServerConfig::with_single_cert(vec![cert], key.into())
        .map_err(|e| format!("QUIC 服务配置失败: {e}"))
}

#[derive(Debug)]
struct SkipServerVerification(Arc<rustls::crypto::CryptoProvider>);

impl SkipServerVerification {
    fn new() -> Arc<Self> {
        Arc::new(Self(Arc::new(rustls::crypto::ring::default_provider())))
    }
}

impl rustls::client::danger::ServerCertVerifier for SkipServerVerification {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn make_client_endpoint() -> Result<Endpoint, String> {
    ensure_crypto_provider();
    let client_crypto = rustls::ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(SkipServerVerification::new())
        .with_no_client_auth();
    let client_config = quinn::ClientConfig::new(Arc::new(
        QuicClientConfig::try_from(client_crypto)
            .map_err(|e| format!("QUIC 客户端配置失败: {e}"))?,
    ));
    let mut endpoint = Endpoint::client(
        "0.0.0.0:0"
            .parse::<SocketAddr>()
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("QUIC 客户端启动失败: {e}"))?;
    endpoint.set_default_client_config(client_config);
    Ok(endpoint)
}

fn ensure_crypto_provider() {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
}

async fn write_control(
    send: &mut SendStream,
    msg: &ControlMessage,
    context: &str,
) -> Result<(), String> {
    let body = serde_json::to_vec(msg).map_err(|e| e.to_string())?;
    send.write_all(&(body.len() as u32).to_be_bytes())
        .await
        .map_err(|e| format!("控制流写入失败 ({context}): {e}"))?;
    send.write_all(&body)
        .await
        .map_err(|e| format!("控制流写入失败 ({context}): {e}"))?;
    Ok(())
}

async fn read_control(recv: &mut RecvStream) -> Result<ControlMessage, String> {
    let mut len = [0u8; 4];
    recv.read_exact(&mut len)
        .await
        .map_err(|e| format!("控制流读取失败: {e}"))?;
    let len = u32::from_be_bytes(len) as usize;
    if len > 8 * 1024 * 1024 {
        return Err("控制消息过大".to_string());
    }
    let mut body = vec![0u8; len];
    recv.read_exact(&mut body)
        .await
        .map_err(|e| format!("控制流读取失败: {e}"))?;
    serde_json::from_slice(&body).map_err(|e| format!("控制消息解析失败: {e}"))
}

pub async fn build_manifest(paths: &[PathBuf], sender: &str) -> Result<FastManifest, String> {
    let mut files = Vec::new();
    for root in paths {
        let meta = tokio::fs::metadata(root)
            .await
            .map_err(|e| format!("无法读取路径 {}: {e}", root.display()))?;
        if meta.is_file() {
            let name = root
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("file")
                .to_string();
            files.push(make_entry(root, &name, "file").await?);
        } else if meta.is_dir() {
            let base = root.parent().unwrap_or_else(|| Path::new(""));
            for entry in walkdir::WalkDir::new(root)
                .into_iter()
                .filter_map(|e| e.ok())
            {
                let path = entry.path();
                if path.is_file() {
                    let rel = path
                        .strip_prefix(base)
                        .map_err(|e| e.to_string())?
                        .to_string_lossy()
                        .replace('\\', "/");
                    files.push(make_entry(path, &rel, "folder").await?);
                }
            }
        }
    }
    if files.is_empty() {
        return Err("没有可发送的文件".to_string());
    }
    Ok(FastManifest {
        protocol_version: 1,
        transfer_id: Uuid::new_v4(),
        sender: sender.to_string(),
        files,
    })
}

async fn make_entry(path: &Path, relative: &str, source_kind: &str) -> Result<FastFile, String> {
    let meta = tokio::fs::metadata(path)
        .await
        .map_err(|e| format!("读取文件元数据失败: {e}"))?;
    let hash = sha256_file(path).await?;
    Ok(FastFile {
        id: Uuid::new_v4(),
        relative_path: relative.to_string(),
        size: meta.len(),
        sha256_hex: hex::encode(hash),
        chunk_size: CHUNK_SIZE,
        chunk_count: chunk_count(meta.len(), CHUNK_SIZE),
        source_kind: source_kind.to_string(),
    })
}

fn chunk_count(size: u64, chunk_size: u64) -> u64 {
    if size == 0 {
        0
    } else {
        (size + chunk_size - 1) / chunk_size
    }
}

async fn sha256_file(path: &Path) -> Result<[u8; 32], String> {
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|e| format!("打开文件失败: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .await
            .map_err(|e| format!("读取文件失败: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().into())
}

fn safe_relative_path(path: &str) -> Result<PathBuf, String> {
    let p = Path::new(path);
    if p.is_absolute() {
        return Err("绝对路径已拒绝".to_string());
    }
    let mut out = PathBuf::new();
    for component in p.components() {
        match component {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            _ => return Err(format!("不安全的路径: {path}")),
        }
    }
    if out.as_os_str().is_empty() {
        return Err("空路径".to_string());
    }
    Ok(out)
}

fn unique_dir_path(base: &Path, name: &str) -> PathBuf {
    let mut candidate = base.join(name);
    let mut index = 2;
    while candidate.exists() {
        candidate = base.join(format!("{name} ({index})"));
        index += 1;
    }
    candidate
}

fn unique_final_path(root: &Path, rel: &Path) -> PathBuf {
    let candidate = root.join(rel);
    if !candidate.exists() {
        return candidate;
    }
    let stem = rel.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = rel.extension().and_then(|s| s.to_str()).unwrap_or_default();
    let mut index = 2;
    loop {
        let name = if ext.is_empty() {
            format!("{stem} ({index})")
        } else {
            format!("{stem} ({index}).{ext}")
        };
        let candidate = root.join(name);
        if !candidate.exists() {
            return candidate;
        }
        index += 1;
    }
}

fn manifest_folder_root(manifest: &FastManifest) -> Option<String> {
    manifest
        .files
        .iter()
        .find(|file| file.source_kind == "folder")
        .and_then(|file| file.relative_path.split('/').next().map(|s| s.to_string()))
}

pub async fn send_transfer<R: Runtime>(
    target: SocketAddr,
    paths: Vec<PathBuf>,
    app: AppHandle<R>,
) -> Result<Uuid, String> {
    let sender = crate::net::get_hostname();
    let manifest = build_manifest(&paths, &sender).await?;
    let transfer_id = manifest.transfer_id;
    let total_bytes: u64 = manifest.files.iter().map(|f| f.size).sum();

    let endpoint = make_client_endpoint()?;
    let conn = endpoint
        .connect(target, "rv-netshare.local")
        .map_err(|e| format!("连接失败: {e}"))?
        .await
        .map_err(|e| format!("连接失败: {e}"))?;
    let (mut send, mut recv) = conn
        .open_bi()
        .await
        .map_err(|e| format!("打开控制流失败: {e}"))?;

    write_control(
        &mut send,
        &ControlMessage::Hello {
            device: sender.clone(),
        },
        "发送 Hello",
    )
    .await?;
    write_control(
        &mut send,
        &ControlMessage::Manifest(manifest.clone()),
        "发送清单",
    )
    .await?;
    match read_control(&mut recv).await? {
        ControlMessage::Accept { transfer_id: id } if id == transfer_id => {}
        ControlMessage::Reject { reason } => return Err(format!("接收方拒绝: {reason}")),
        ControlMessage::Error { message, .. } => return Err(message),
        _ => return Err("接收方响应异常".to_string()),
    }

    let sources = build_sources(&paths, &manifest)?;

    let sem = Arc::new(Semaphore::new(MAX_PARALLEL_STREAMS));
    let sent = Arc::new(AtomicU64::new(0));
    let start = Instant::now();
    let mut folder_totals: HashMap<String, u64> = HashMap::new();
    for entry in &manifest.files {
        if entry.source_kind == "folder" {
            let root = entry
                .relative_path
                .split('/')
                .next()
                .unwrap_or("")
                .to_string();
            *folder_totals.entry(root).or_default() += entry.size;
        }
    }
    let mut folder_sent: HashMap<String, Arc<AtomicU64>> = HashMap::new();
    let mut handles = Vec::new();
    for entry in &manifest.files {
        let source = sources
            .get(&entry.id)
            .ok_or_else(|| format!("找不到文件: {}", entry.relative_path))?
            .clone();
        let is_folder = entry.source_kind == "folder";
        let progress_root = if is_folder {
            entry
                .relative_path
                .split('/')
                .next()
                .unwrap_or("")
                .to_string()
        } else {
            String::new()
        };
        let file_sent = if is_folder {
            folder_sent
                .entry(progress_root.clone())
                .or_insert_with(|| Arc::new(AtomicU64::new(0)))
                .clone()
        } else {
            Arc::new(AtomicU64::new(0))
        };
        let file_total = if is_folder {
            folder_totals
                .get(&progress_root)
                .copied()
                .unwrap_or(entry.size)
        } else {
            entry.size
        };
        let display_file = if is_folder {
            progress_root.clone()
        } else {
            entry.relative_path.clone()
        };
        let source_kind = entry.source_kind.clone();
        for index in 0..entry.chunk_count {
            let permit = sem
                .clone()
                .acquire_owned()
                .await
                .map_err(|e| e.to_string())?;
            let conn = conn.clone();
            let entry = entry.clone();
            let source = source.clone();
            let sent = sent.clone();
            let start = start;
            let app = app.clone();
            let total = total_bytes;
            let transfer_id = transfer_id;
            let file_sent = file_sent.clone();
            let file_total = file_total;
            let display_file = display_file.clone();
            let source_kind = source_kind.clone();
            let handle = tokio::spawn(async move {
                let _permit = permit;
                let offset = index * entry.chunk_size;
                let len = ((entry.size - offset).min(entry.chunk_size)) as usize;
                let data = read_chunk(&source, offset, len).await?;
                let hash: [u8; 32] = Sha256::digest(&data).into();
                let header = ChunkHeader {
                    transfer_id,
                    file_id: entry.id,
                    chunk_index: index,
                    offset,
                    len: data.len() as u32,
                    sha256: hash.to_vec(),
                };
                let mut stream = conn.open_uni().await.map_err(|e| e.to_string())?;
                let header_bytes = serde_json::to_vec(&header).map_err(|e| e.to_string())?;
                stream
                    .write_all(&(header_bytes.len() as u32).to_be_bytes())
                    .await
                    .map_err(|e| e.to_string())?;
                stream
                    .write_all(&header_bytes)
                    .await
                    .map_err(|e| e.to_string())?;
                stream.write_all(&data).await.map_err(|e| e.to_string())?;
                stream.finish().map_err(|e| e.to_string())?;
                let total_sent =
                    sent.fetch_add(data.len() as u64, Ordering::Relaxed) + data.len() as u64;
                let speed_bps = if start.elapsed().as_secs() > 0 {
                    total_sent / start.elapsed().as_secs()
                } else {
                    0
                };
                let file_done =
                    file_sent.fetch_add(data.len() as u64, Ordering::Relaxed) + data.len() as u64;
                let _ = app.emit(
                    "fast-progress",
                    &FastProgressEvent {
                        transfer_id,
                        phase: "send".to_string(),
                        file: display_file.clone(),
                        sent_bytes: total_sent,
                        total_bytes: total,
                        file_sent_bytes: file_done,
                        file_total_bytes: file_total,
                        source_kind: source_kind.clone(),
                        speed_bps,
                    },
                );
                Ok::<(), String>(())
            });
            handles.push(handle);
        }
    }
    for handle in handles {
        handle.await.map_err(|e| format!("发送任务失败: {e}"))??;
    }

    write_control(
        &mut send,
        &ControlMessage::Complete { transfer_id },
        "发送完成",
    )
    .await?;
    send.finish().map_err(|e| e.to_string())?;
    match tokio::time::timeout(Duration::from_secs(10), read_control(&mut recv)).await {
        Ok(Ok(ControlMessage::Error { message, .. })) => return Err(message),
        _ => {}
    }
    conn.close(0u32.into(), b"done");
    Ok(transfer_id)
}

fn build_sources(
    paths: &[PathBuf],
    manifest: &FastManifest,
) -> Result<HashMap<Uuid, PathBuf>, String> {
    let mut available = manifest.files.clone();
    let mut sources = HashMap::new();
    for root in paths {
        if root.is_file() {
            let name = root
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("file")
                .to_string();
            if let Some(pos) = available.iter().position(|f| f.relative_path == name) {
                let entry = available.remove(pos);
                sources.insert(entry.id, root.clone());
            }
        } else if root.is_dir() {
            let base = root.parent().unwrap_or_else(|| Path::new(""));
            for entry in walkdir::WalkDir::new(root)
                .into_iter()
                .filter_map(|e| e.ok())
            {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let rel = path
                    .strip_prefix(base)
                    .map_err(|e| e.to_string())?
                    .to_string_lossy()
                    .replace('\\', "/");
                if let Some(pos) = available.iter().position(|f| f.relative_path == rel) {
                    let file_entry = available.remove(pos);
                    sources.insert(file_entry.id, path.to_path_buf());
                }
            }
        }
    }
    if sources.len() != manifest.files.len() {
        return Err("发送文件映射失败".to_string());
    }
    Ok(sources)
}

async fn read_chunk(path: &Path, offset: u64, len: usize) -> Result<Vec<u8>, String> {
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|e| format!("打开文件失败: {e}"))?;
    file.seek(std::io::SeekFrom::Start(offset))
        .await
        .map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; len];
    file.read_exact(&mut buf)
        .await
        .map_err(|e| format!("读取文件失败: {e}"))?;
    Ok(buf)
}

struct ChunkTracker {
    files: HashMap<Uuid, FastFile>,
    remaining: Mutex<HashMap<Uuid, u64>>,
    received_by_file: Mutex<HashMap<Uuid, u64>>,
    total_remaining: AtomicU64,
    received_bytes: AtomicU64,
    total_bytes: u64,
    error: Mutex<Option<String>>,
    started: Instant,
}

impl ChunkTracker {
    fn new(manifest: &FastManifest) -> Self {
        let mut files = HashMap::new();
        let mut remaining = HashMap::new();
        let mut total_remaining = 0u64;
        let mut total_bytes = 0u64;
        for file in &manifest.files {
            files.insert(file.id, file.clone());
            remaining.insert(file.id, file.chunk_count);
            total_remaining += file.chunk_count;
            total_bytes += file.size;
        }
        Self {
            files,
            remaining: Mutex::new(remaining),
            received_by_file: Mutex::new(HashMap::new()),
            total_remaining: AtomicU64::new(total_remaining),
            received_bytes: AtomicU64::new(0),
            total_bytes,
            error: Mutex::new(None),
            started: Instant::now(),
        }
    }

    fn remaining(&self) -> u64 {
        self.total_remaining.load(Ordering::Relaxed)
    }

    fn fail(&self, message: String) {
        let mut error = self.error.lock().unwrap();
        if error.is_none() {
            *error = Some(message);
        }
    }

    fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }

    fn mark_chunk(&self, file_id: Uuid, chunk_index: u64) -> Result<(), String> {
        let file = self
            .files
            .get(&file_id)
            .ok_or_else(|| "未知文件 ID".to_string())?;
        if chunk_index >= file.chunk_count {
            return Err(format!("分块索引越界: {chunk_index}"));
        }
        let mut remaining = self.remaining.lock().unwrap();
        let remaining = remaining
            .get_mut(&file_id)
            .ok_or_else(|| "未知文件 ID".to_string())?;
        if *remaining == 0 {
            return Err(format!("文件分块重复: {chunk_index}"));
        }
        *remaining -= 1;
        self.total_remaining.fetch_sub(1, Ordering::Relaxed);
        Ok(())
    }
}

async fn handle_connection<R: Runtime>(conn: Connection, app: &AppHandle<R>) -> Result<(), String> {
    let (mut send, mut recv) = conn
        .accept_bi()
        .await
        .map_err(|e| format!("接受控制流失败: {e}"))?;
    let _ = read_control(&mut recv).await?;
    let manifest = match read_control(&mut recv).await? {
        ControlMessage::Manifest(manifest) => manifest,
        _ => return Err("缺少传输清单".to_string()),
    };
    if let Err(err) = run_receive_session(&conn, app, &manifest, &mut send, &mut recv).await {
        let _ = write_control(
            &mut send,
            &ControlMessage::Error {
                transfer_id: manifest.transfer_id,
                message: err.clone(),
            },
            "回传错误",
        )
        .await;
        return Err(err);
    }
    Ok(())
}

async fn run_receive_session<R: Runtime>(
    conn: &Connection,
    app: &AppHandle<R>,
    manifest: &FastManifest,
    send: &mut SendStream,
    recv: &mut RecvStream,
) -> Result<(), String> {
    write_control(
        send,
        &ControlMessage::Accept {
            transfer_id: manifest.transfer_id,
        },
        "发送 Accept",
    )
    .await?;

    let state = app.state::<AppState>();
    let fast_root = crate::receive_root_dir(&state).join("fast");
    let root = match manifest_folder_root(manifest) {
        Some(name) => unique_dir_path(&fast_root, &name),
        None => fast_root.clone(),
    };
    tokio::fs::create_dir_all(&root)
        .await
        .map_err(|e| format!("创建接收目录失败: {e}"))?;
    if manifest_folder_root(manifest).is_some() {
        let manifest_json = serde_json::to_string_pretty(manifest).map_err(|e| e.to_string())?;
        tokio::fs::write(root.join("manifest.json"), manifest_json)
            .await
            .map_err(|e| format!("保存传输清单失败: {e}"))?;
    }

    let tracker = Arc::new(ChunkTracker::new(manifest));
    let mut chunk_tasks = Vec::new();
    while tracker.remaining() > 0 {
        if let Some(error) = tracker.error() {
            return Err(error);
        }
        let stream = match tokio::time::timeout(Duration::from_secs(120), conn.accept_uni()).await {
            Ok(Ok(stream)) => stream,
            Ok(Err(_)) => break,
            Err(_) => return Err("等待分块数据超时".to_string()),
        };
        let tracker = tracker.clone();
        let root = root.clone();
        let app = app.clone();
        let transfer_id = manifest.transfer_id;
        let sender = manifest.sender.clone();
        chunk_tasks.push(tokio::spawn(async move {
            if let Err(err) =
                receive_chunk_stream(stream, &tracker, &root, &app, transfer_id, &sender).await
            {
                tracker.fail(err);
            }
        }));
    }
    for task in chunk_tasks {
        let _ = task.await;
    }
    if let Some(error) = tracker.error() {
        return Err(error);
    }

    let _ = tokio::time::timeout(Duration::from_secs(600), read_control(recv))
        .await
        .map_err(|_| "等待发送方完成超时".to_string())??;
    let mut saved_files: Vec<(FastFile, PathBuf)> = Vec::new();
    for file in &manifest.files {
        let path = finalize_file(&root, file).await?;
        saved_files.push((file.clone(), path));
    }
    if let Ok(dir) = crate::storage::ensure_data_dir(&state) {
        let peer = conn.remote_address().ip().to_string();
        let now = crate::storage::now_secs();
        if let Some(folder_name) = manifest_folder_root(manifest) {
            let record = crate::storage::AccessRecord {
                id: format!("fast-folder-{}", manifest.transfer_id),
                share_id: manifest.transfer_id.to_string(),
                share_name: folder_name,
                path: root.display().to_string(),
                bytes: saved_files.iter().map(|(file, _)| file.size).sum(),
                timestamp: now,
                peer: peer.clone(),
                user_agent: None,
                status: "success".to_string(),
                kind: "fast".to_string(),
            };
            let _ = crate::storage::append_history(&dir, &record);
            crate::storage::emit_access_event(app, &record);
        } else {
            for (file, path) in &saved_files {
                let record = crate::storage::AccessRecord {
                    id: format!("fast-{}-{}", manifest.transfer_id, file.id),
                    share_id: manifest.transfer_id.to_string(),
                    share_name: file.relative_path.clone(),
                    path: path.display().to_string(),
                    bytes: file.size,
                    timestamp: now,
                    peer: peer.clone(),
                    user_agent: None,
                    status: "success".to_string(),
                    kind: "fast".to_string(),
                };
                let _ = crate::storage::append_history(&dir, &record);
                crate::storage::emit_access_event(app, &record);
            }
        }
    }
    write_control(
        send,
        &ControlMessage::Complete {
            transfer_id: manifest.transfer_id,
        },
        "发送 Complete",
    )
    .await?;
    let _ = send.finish();
    let _ = app.emit(
        "fast-received",
        &FastReceivedEvent {
            transfer_id: manifest.transfer_id,
            sender: manifest.sender.clone(),
            files: saved_files
                .iter()
                .map(|(_, path)| path.display().to_string())
                .collect(),
            directory: root.display().to_string(),
            folder: manifest
                .files
                .iter()
                .any(|file| file.source_kind == "folder"),
        },
    );
    let _ = tokio::time::timeout(Duration::from_secs(3), conn.closed()).await;
    Ok(())
}

async fn receive_chunk_stream<R: Runtime>(
    mut stream: RecvStream,
    tracker: &ChunkTracker,
    root: &Path,
    app: &AppHandle<R>,
    transfer_id: Uuid,
    sender: &str,
) -> Result<(), String> {
    let mut len = [0u8; 4];
    stream
        .read_exact(&mut len)
        .await
        .map_err(|e| format!("读取分块头失败: {e}"))?;
    let len = u32::from_be_bytes(len) as usize;
    if len > 1024 * 1024 {
        return Err("分块头过大".to_string());
    }
    let mut header_bytes = vec![0u8; len];
    stream
        .read_exact(&mut header_bytes)
        .await
        .map_err(|e| format!("读取分块头失败: {e}"))?;
    let header: ChunkHeader = serde_json::from_slice(&header_bytes).map_err(|e| e.to_string())?;
    let file = tracker
        .files
        .get(&header.file_id)
        .ok_or_else(|| format!("未知文件 ID: {}", header.file_id))?;
    let file_total = file.size;
    if header.transfer_id != transfer_id {
        return Err("分块传输 ID 不匹配".to_string());
    }
    if header.chunk_index >= file.chunk_count {
        return Err(format!("分块索引越界: {}", header.chunk_index));
    }
    let expected_len = ((file.size - header.offset).min(file.chunk_size)) as u32;
    if header.len != expected_len || header.offset != header.chunk_index * file.chunk_size {
        return Err(format!("分块长度或偏移不匹配: {}", file.relative_path));
    }
    let mut data = vec![0u8; header.len as usize];
    stream
        .read_exact(&mut data)
        .await
        .map_err(|e| format!("读取分块数据失败: {e}"))?;

    let actual: [u8; 32] = Sha256::digest(&data).into();
    if actual.as_slice() != header.sha256.as_slice() {
        return Err(format!("分块校验失败: {}", header.file_id));
    }
    let part = root
        .join(".lan-transfer")
        .join("parts")
        .join(format!("{}.part", header.file_id));
    write_chunk(&part, header.offset, &data).await?;
    tracker.mark_chunk(header.file_id, header.chunk_index)?;
    let received = tracker
        .received_bytes
        .fetch_add(data.len() as u64, Ordering::Relaxed)
        + data.len() as u64;
    let file_sent = {
        let mut by_file = tracker.received_by_file.lock().unwrap();
        let value = by_file.entry(header.file_id).or_default();
        *value += data.len() as u64;
        *value
    };
    let elapsed = tracker.started.elapsed().as_secs();
    let speed_bps = if elapsed > 0 { received / elapsed } else { 0 };
    let _ = app.emit(
        "fast-progress",
        &FastProgressEvent {
            transfer_id,
            phase: "receive".to_string(),
            file: tracker
                .files
                .get(&header.file_id)
                .map(|f| f.relative_path.clone())
                .unwrap_or_else(|| header.file_id.to_string()),
            sent_bytes: received,
            total_bytes: tracker.total_bytes,
            file_sent_bytes: file_sent,
            file_total_bytes: file_total,
            source_kind: tracker
                .files
                .get(&header.file_id)
                .map(|f| f.source_kind.clone())
                .unwrap_or_else(|| "file".to_string()),
            speed_bps,
        },
    );
    let _ = sender;
    Ok(())
}

async fn write_chunk(path: &Path, offset: u64, data: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("创建分块目录失败: {e}"))?;
    }
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .read(true)
        .open(path)
        .await
        .map_err(|e| format!("打开分块文件失败: {e}"))?;
    file.seek(std::io::SeekFrom::Start(offset))
        .await
        .map_err(|e| e.to_string())?;
    file.write_all(data)
        .await
        .map_err(|e| format!("写入分块失败: {e}"))?;
    file.flush().await.map_err(|e| e.to_string())?;
    Ok(())
}

async fn finalize_file(root: &Path, file: &FastFile) -> Result<PathBuf, String> {
    let part = root
        .join(".lan-transfer")
        .join("parts")
        .join(format!("{}.part", file.id));
    if !part.exists() {
        if let Some(parent) = part.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| format!("创建分块目录失败: {e}"))?;
        }
        tokio::fs::write(&part, [])
            .await
            .map_err(|e| e.to_string())?;
    }
    let rel = safe_relative_path(&file.relative_path)?;
    let final_path = unique_final_path(root, &rel);
    if let Some(parent) = final_path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("创建目标目录失败: {e}"))?;
    }
    tokio::fs::rename(&part, &final_path)
        .await
        .map_err(|e| format!("文件落盘失败: {e}"))?;
    Ok(final_path)
}

async fn discovery_loop(fast_port: u16, shutdown: Arc<AtomicBool>) {
    let bind = format!("0.0.0.0:{}", fast_port + DISCOVERY_PORT_OFFSET);
    let socket = match tokio::net::UdpSocket::bind(&bind).await {
        Ok(socket) => socket,
        Err(err) => {
            eprintln!("[fast] discovery socket failed: {err}");
            return;
        }
    };
    let mut buf = [0u8; 1024];
    while !shutdown.load(Ordering::Relaxed) {
        let result = tokio::time::timeout(Duration::from_secs(1), socket.recv_from(&mut buf)).await;
        match result {
            Ok(Ok((n, addr))) if &buf[..n] == b"LAN_TRANSFER_DISCOVER_V1" => {
                let local_ip = crate::net::get_local_ip().unwrap_or_else(|_| addr.ip().to_string());
                let response = format!(
                    "LAN_TRANSFER_DEVICE_V1:{}|{}|{}",
                    crate::net::get_hostname(),
                    local_ip,
                    fast_port
                );
                let _ = socket.send_to(response.as_bytes(), addr).await;
            }
            _ => {}
        }
    }
}

pub async fn discover_peers(timeout_ms: u64) -> Result<Vec<FastPeer>, String> {
    let socket = tokio::net::UdpSocket::bind("0.0.0.0:0")
        .await
        .map_err(|e| e.to_string())?;
    socket.set_broadcast(true).map_err(|e| e.to_string())?;
    let port = fast_service_port().unwrap_or(DEFAULT_FAST_PORT) + DISCOVERY_PORT_OFFSET;
    socket
        .send_to(b"LAN_TRANSFER_DISCOVER_V1", ("255.255.255.255", port))
        .await
        .map_err(|e| e.to_string())?;

    let mut peers = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(200));
    let mut buf = [0u8; 1024];
    while Instant::now() < deadline {
        let remain = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(remain, socket.recv_from(&mut buf)).await {
            Ok(Ok((n, _addr))) => {
                let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                if let Some(rest) = text.strip_prefix("LAN_TRANSFER_DEVICE_V1:") {
                    let parts: Vec<&str> = rest.splitn(3, '|').collect();
                    if parts.len() == 3 {
                        let name = parts[0].to_string();
                        let ip = parts[1].to_string();
                        let port = parts[2].to_string();
                        peers.push(FastPeer {
                            name,
                            address: format!("{ip}:{port}"),
                        });
                    }
                }
            }
            _ => break,
        }
    }
    peers.sort_by(|a, b| a.address.cmp(&b.address));
    peers.dedup_by(|a, b| a.address == b.address);
    Ok(peers)
}

pub fn scan_received_files(root: &Path) -> Result<Vec<FastReceivedFile>, String> {
    if !root.exists() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    let mut manifest_cache: HashMap<String, HashMap<String, String>> = HashMap::new();
    for entry in walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        if rel.contains(".lan-transfer/")
            || rel.ends_with(".part")
            || rel == "manifest.json"
            || rel.ends_with("/manifest.json")
        {
            continue;
        }
        let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
        let directory = path.parent().unwrap_or(root).display().to_string();
        let first_segment = rel.split('/').next().unwrap_or("");
        let transfer_root = if first_segment.is_empty() {
            root.to_path_buf()
        } else {
            root.join(first_segment)
        };
        let root_key = transfer_root.display().to_string();
        let source_kinds = manifest_cache.entry(root_key).or_insert_with(|| {
            let manifest_path = transfer_root.join("manifest.json");
            let mut kinds = HashMap::new();
            if let Ok(raw) = std::fs::read_to_string(manifest_path) {
                if let Ok(manifest) = serde_json::from_str::<FastManifest>(&raw) {
                    for file in manifest.files {
                        kinds.insert(file.relative_path.clone(), file.source_kind);
                    }
                }
            }
            kinds
        });
        let source_kind = source_kinds.get(&rel).cloned().unwrap_or_else(|| {
            if rel.contains('/') {
                "folder".to_string()
            } else {
                "file".to_string()
            }
        });
        files.push(FastReceivedFile {
            path: path.display().to_string(),
            directory,
            root: transfer_root.display().to_string(),
            relative_path: rel,
            size: meta.len(),
            source_kind,
        });
    }
    files.sort_by(|a, b| b.path.cmp(&a.path));
    Ok(files)
}

pub fn delete_received(root: &Path, paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let canonical_root = root
        .canonicalize()
        .map_err(|e| format!("接收根目录无效: {e}"))?;
    for raw in paths {
        let path = PathBuf::from(raw);
        let canonical = path
            .canonicalize()
            .map_err(|e| format!("路径不存在: {raw} ({e})"))?;
        if !canonical.starts_with(&canonical_root) {
            return Err(format!("拒绝删除接收目录外的路径: {raw}"));
        }
        if canonical.is_dir() {
            std::fs::remove_dir_all(&canonical).map_err(|e| format!("删除文件夹失败: {e}"))?;
        } else {
            std::fs::remove_file(&canonical).map_err(|e| format!("删除文件失败: {e}"))?;
        }
    }
    Ok(())
}

pub fn clear_received(root: &Path) -> Result<(), String> {
    if !root.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(root).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.is_dir() {
            std::fs::remove_dir_all(&path).map_err(|e| format!("清空文件夹失败: {e}"))?;
        } else {
            std::fs::remove_file(&path).map_err(|e| format!("清空文件失败: {e}"))?;
        }
    }
    Ok(())
}

pub fn read_sent_history(dir: &Path) -> Result<Vec<FastSentRecord>, String> {
    let path = dir.join("fast-sent.json");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

pub fn write_sent_history(dir: &Path, records: &[FastSentRecord]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let raw = serde_json::to_string_pretty(records).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("fast-sent.json"), raw).map_err(|e| e.to_string())
}
