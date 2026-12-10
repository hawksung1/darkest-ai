//! Checkpoints: one file holding a text header, the network record and the
//! optimizer record (both burn burnpack bytes). Written atomically: a
//! temporary file in the same directory is fully written and synced, then
//! renamed over the target, so a crash or power loss leaves either the old or
//! the new checkpoint, never a torn one.
//!
//! Layout: `DDTRAIN-CKPT 1\n`, `key=value\n` lines, `end\n`, then
//! `u64 LE` length + network bytes, `u64 LE` length + optimizer bytes.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

use dd_brain::model::{NetConfig, PolicyNet};

use crate::ppo::Trainer;

const MAGIC: &str = "DDTRAIN-CKPT 1\n";

/// Writes `bytes` to `path` atomically (temp file + fsync + rename).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "checkpoint".into());
    let tmp = dir.join(format!(".{name}.tmp-{}", std::process::id()));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    #[cfg(unix)]
    if let Ok(d) = fs::File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Serialises a trainer (network, optimizer, counters) plus extra header keys.
pub fn encode(t: &Trainer, extra: &BTreeMap<String, String>) -> Result<Vec<u8>, String> {
    let cfg = t.net.config();
    let mut head = BTreeMap::new();
    head.insert("iteration".to_string(), t.iteration.to_string());
    head.insert("bc_round".to_string(), t.bc_round.to_string());
    head.insert("seed".to_string(), t.seed.to_string());
    head.insert("obs_dim".to_string(), cfg.obs_dim.to_string());
    head.insert("hidden".to_string(), cfg.hidden.to_string());
    head.insert("actions".to_string(), cfg.actions.to_string());
    for (k, v) in extra {
        if k.contains(['=', '\n']) || v.contains('\n') {
            return Err(format!("bad header entry {k:?}"));
        }
        head.entry(k.clone()).or_insert_with(|| v.clone());
    }
    let net = t.net.to_bytes()?;
    let opt = t.optim.into_bytes().map_err(|e| e.to_string())?.to_vec();
    let mut out = Vec::with_capacity(net.len() + opt.len() + 512);
    out.extend_from_slice(MAGIC.as_bytes());
    for (k, v) in &head {
        out.extend_from_slice(format!("{k}={v}\n").as_bytes());
    }
    out.extend_from_slice(b"end\n");
    for part in [&net, &opt] {
        out.extend_from_slice(&(part.len() as u64).to_le_bytes());
        out.extend_from_slice(part);
    }
    Ok(out)
}

/// A decoded checkpoint.
#[derive(Debug, Clone)]
pub struct Checkpoint {
    /// Header keys.
    pub header: BTreeMap<String, String>,
    /// Network record bytes.
    pub net: Vec<u8>,
    /// Optimizer record bytes.
    pub optim: Vec<u8>,
}

impl Checkpoint {
    /// Parses checkpoint bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let rest = bytes
            .strip_prefix(MAGIC.as_bytes())
            .ok_or("not a dd-train checkpoint (bad magic)")?;
        let mut header = BTreeMap::new();
        let mut pos = 0;
        loop {
            let end = rest[pos..]
                .iter()
                .position(|&b| b == b'\n')
                .ok_or("truncated header")?;
            let line = std::str::from_utf8(&rest[pos..pos + end]).map_err(|e| e.to_string())?;
            pos += end + 1;
            if line == "end" {
                break;
            }
            let (k, v) = line.split_once('=').ok_or("bad header line")?;
            header.insert(k.to_string(), v.to_string());
        }
        let mut parts = Vec::new();
        for _ in 0..2 {
            let len_bytes: [u8; 8] = rest
                .get(pos..pos + 8)
                .ok_or("truncated length")?
                .try_into()
                .map_err(|_| "bad length")?;
            let len = usize::try_from(u64::from_le_bytes(len_bytes)).map_err(|e| e.to_string())?;
            pos += 8;
            let part = rest.get(pos..pos + len).ok_or("truncated record")?;
            parts.push(part.to_vec());
            pos += len;
        }
        if pos != rest.len() {
            return Err("trailing bytes after checkpoint".into());
        }
        let optim = parts.pop().unwrap_or_default();
        let net = parts.pop().unwrap_or_default();
        Ok(Checkpoint { header, net, optim })
    }

    /// Integer header value.
    pub fn get_u64(&self, key: &str) -> Result<u64, String> {
        self.header
            .get(key)
            .ok_or_else(|| format!("missing header key {key}"))?
            .parse()
            .map_err(|e| format!("header {key}: {e}"))
    }

    /// Network shape from the header.
    pub fn net_config(&self) -> Result<NetConfig, String> {
        Ok(NetConfig {
            obs_dim: self.get_u64("obs_dim")? as usize,
            hidden: self.get_u64("hidden")? as usize,
            actions: self.get_u64("actions")? as usize,
        })
    }

    /// Restores network, optimizer and counters into `t` (shapes must match).
    pub fn restore(&self, t: &mut Trainer) -> Result<(), String> {
        let cfg = self.net_config()?;
        if cfg != t.net.config() {
            return Err(format!(
                "checkpoint shape {cfg:?} != trainer {:?}",
                t.net.config()
            ));
        }
        let net = PolicyNet::new(cfg, 0, &t.device).load_bytes(&self.net)?;
        let optim = Trainer::make_optim(&t.cfg)
            .from_bytes(burn::tensor::Bytes::from_bytes_vec(self.optim.clone()))
            .map_err(|e| e.to_string())?;
        t.net = net;
        t.optim = optim;
        t.iteration = self.get_u64("iteration")?;
        t.bc_round = self.get_u64("bc_round")?;
        t.seed = self.get_u64("seed")?;
        Ok(())
    }
}

/// Saves a trainer checkpoint atomically.
pub fn save(path: &Path, t: &Trainer, extra: &BTreeMap<String, String>) -> Result<(), String> {
    let bytes = encode(t, extra)?;
    write_atomic(path, &bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Loads a checkpoint file.
pub fn load(path: &Path) -> Result<Checkpoint, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Checkpoint::decode(&bytes)
}
