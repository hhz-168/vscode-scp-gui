//! SSH connection setup: host key verification and authentication.

use crate::{ScpBackend, SftpBackend, SshBackend, SshHandle};
use russh::client::{self, AuthResult, KeyboardInteractiveAuthResponse};
use russh::keys::agent::client::AgentClient;
use russh::keys::{self, HashAlg, PrivateKeyWithHashAlg, PublicKey};
use russh::MethodKind;
use russh_sftp::client::{Config as SftpConfig, SftpSession};
use scpgui_core::error::{Error, ErrorCode, Result};
use scpgui_core::spec::{SshAuth, SshSpec};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

pub struct Client {
    host: String,
    port: u16,
    accept: Option<String>,
    known_hosts: Option<PathBuf>,
    /// Why the key was rejected (read after `connect` failed).
    issue: Arc<Mutex<Option<Error>>>,
}

fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &russh::keys::PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        let key: PublicKey = match server_public_key {
            russh::keys::PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            russh::keys::PublicKeyOrCertificate::Certificate(c) => {
                PublicKey::new(c.public_key().clone(), "")
            }
        };
        let fp = fingerprint(&key);
        let check = match &self.known_hosts {
            Some(p) => keys::known_hosts::check_known_hosts_path(&self.host, self.port, &key, p),
            None => keys::known_hosts::check_known_hosts(&self.host, self.port, &key),
        };
        match check {
            Ok(true) => Ok(true),
            Ok(false) => {
                if self.accept.as_deref() == Some(fp.as_str()) {
                    // user confirmed this fingerprint: remember it like OpenSSH does
                    let _ = match &self.known_hosts {
                        Some(p) => {
                            if let Some(dir) = p.parent() {
                                let _ = std::fs::create_dir_all(dir);
                            }
                            keys::known_hosts::learn_known_hosts_path(
                                &self.host, self.port, &key, p,
                            )
                        }
                        None => {
                            if let Some(h) = dirs_home() {
                                let _ = std::fs::create_dir_all(h.join(".ssh"));
                            }
                            keys::known_hosts::learn_known_hosts(&self.host, self.port, &key)
                        }
                    };
                    return Ok(true);
                }
                *self.issue.lock().unwrap() = Some(
                    Error::new(
                        ErrorCode::HostKeyUnknown,
                        format!(
                            "The authenticity of host {} can't be established ({fp})",
                            self.host
                        ),
                    )
                    .with_data(serde_json_obj(
                        &self.host,
                        self.port,
                        key.algorithm().as_ref(),
                        &fp,
                    )),
                );
                Ok(false)
            }
            Err(keys::Error::KeyChanged { line }) => {
                *self.issue.lock().unwrap() = Some(
                    Error::new(
                        ErrorCode::HostKeyChanged,
                        format!(
                            "WARNING: the host key for {} has changed (known_hosts line {line}). \
                             This could mean someone is eavesdropping, or the server was reinstalled.",
                            self.host
                        ),
                    )
                    .with_data(serde_json_obj(&self.host, self.port, key.algorithm().as_ref(), &fp)),
                );
                Ok(false)
            }
            Err(e) => {
                *self.issue.lock().unwrap() = Some(Error::new(
                    ErrorCode::Io,
                    format!("Cannot read known_hosts: {e}"),
                ));
                Ok(false)
            }
        }
    }
}

fn dirs_home() -> Option<PathBuf> {
    std::env::home_dir()
}

fn serde_json_obj(host: &str, port: u16, alg: &str, fp: &str) -> serde_json::Value {
    serde_json::json!({ "host": host, "port": port, "algorithm": alg, "fingerprint": fp })
}

fn auth_failed(msg: impl Into<String>) -> Error {
    Error::new(ErrorCode::AuthFailed, msg)
}

async fn auth_password(h: &mut SshHandle, user: &str, password: &str) -> Result<bool> {
    let r = h
        .authenticate_password(user, password)
        .await
        .map_err(|e| Error::connection(e.to_string()))?;
    if r.success() {
        return Ok(true);
    }
    // Many servers expose password login only through keyboard-interactive.
    let kbd = match &r {
        AuthResult::Failure {
            remaining_methods, ..
        } => remaining_methods
            .iter()
            .any(|m| matches!(m, MethodKind::KeyboardInteractive)),
        _ => false,
    };
    if !kbd {
        return Ok(false);
    }
    let mut resp = h
        .authenticate_keyboard_interactive_start(user, None)
        .await
        .map_err(|e| Error::connection(e.to_string()))?;
    for _ in 0..4 {
        match resp {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                let answers = prompts.iter().map(|_| password.to_string()).collect();
                resp = h
                    .authenticate_keyboard_interactive_respond(answers)
                    .await
                    .map_err(|e| Error::connection(e.to_string()))?;
            }
        }
    }
    Ok(false)
}

async fn auth_key(
    h: &mut SshHandle,
    user: &str,
    path: &str,
    passphrase: Option<&str>,
) -> Result<bool> {
    let p = expand(path);
    if p.ends_with(".pub") {
        return Err(Error::invalid(
            "Please select a private key file, not the public key (.pub)",
        ));
    }
    if !std::path::Path::new(&p).is_file() {
        return Err(Error::new(
            ErrorCode::NotFound,
            format!("Private key file does not exist: {p}"),
        ));
    }
    let key = match keys::load_secret_key(&p, passphrase.filter(|s| !s.is_empty())) {
        Ok(k) => k,
        Err(keys::Error::KeyIsEncrypted) => {
            return Err(auth_failed("The private key is protected by a passphrase")
                .with_data(serde_json::json!({ "needs_passphrase": true })));
        }
        Err(e) => {
            let msg = e.to_string();
            // with a passphrase given: if the key still reports "encrypted" without one, the passphrase was wrong
            let wrong_pass = passphrase.is_some_and(|p| !p.is_empty())
                && matches!(
                    keys::load_secret_key(&p, None),
                    Err(keys::Error::KeyIsEncrypted)
                );
            return Err(if wrong_pass {
                auth_failed("Wrong passphrase for the private key")
                    .with_data(serde_json::json!({ "needs_passphrase": true }))
            } else {
                Error::new(
                    ErrorCode::InvalidArgument,
                    format!("Cannot read private key: {msg}"),
                )
            });
        }
    };
    let hash = h
        .best_supported_rsa_hash()
        .await
        .map_err(|e| Error::connection(e.to_string()))?
        .flatten();
    let r = h
        .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
        .await
        .map_err(|e| Error::connection(e.to_string()))?;
    Ok(r.success())
}

async fn connect_agent(
) -> Result<AgentClient<Box<dyn keys::agent::client::AgentStream + Send + Unpin>>> {
    #[cfg(windows)]
    {
        if let Ok(c) = AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent").await {
            return Ok(c.dynamic());
        }
        if let Ok(c) = AgentClient::connect_pageant().await {
            return Ok(c.dynamic());
        }
        Err(auth_failed(
            "No ssh-agent found (start the 'OpenSSH Authentication Agent' service or Pageant)",
        ))
    }
    #[cfg(not(windows))]
    {
        AgentClient::connect_env()
            .await
            .map(|c| c.dynamic())
            .map_err(|_| auth_failed("No ssh-agent found (SSH_AUTH_SOCK is not set)"))
    }
}

async fn auth_agent(h: &mut SshHandle, user: &str) -> Result<bool> {
    let mut agent = connect_agent().await?;
    let ids = agent
        .request_identities()
        .await
        .map_err(|e| auth_failed(format!("ssh-agent error: {e}")))?;
    if ids.is_empty() {
        return Err(auth_failed(
            "The ssh-agent holds no identities (ssh-add your key)",
        ));
    }
    let hash = h
        .best_supported_rsa_hash()
        .await
        .map_err(|e| Error::connection(e.to_string()))?
        .flatten();
    for id in ids {
        let pk = id.public_key().into_owned();
        match h
            .authenticate_publickey_with(user, pk, hash, &mut agent)
            .await
        {
            Ok(r) if r.success() => return Ok(true),
            _ => continue,
        }
    }
    Ok(false)
}

fn expand(p: &str) -> String {
    if let Some(rest) = p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")) {
        if let Some(h) = dirs_home() {
            return h.join(rest).to_string_lossy().into_owned();
        }
    }
    p.to_string()
}

/// Open an SSH connection: tries the SFTP subsystem first and falls back to SCP when SFTP is unavailable.
pub async fn connect_ssh(spec: &SshSpec) -> Result<SshBackend> {
    let issue = Arc::new(Mutex::new(None));
    let handler = Client {
        host: spec.host.clone(),
        port: spec.port,
        accept: spec.accept_host_key.clone(),
        known_hosts: spec
            .known_hosts
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("SCPGUI_KNOWN_HOSTS").map(PathBuf::from)),
        issue: issue.clone(),
    };
    let config = client::Config {
        keepalive_interval: Some(Duration::from_secs(20)),
        keepalive_max: 3,
        window_size: 8 * 1024 * 1024,
        nodelay: true,
        ..Default::default()
    };

    let addr = (spec.host.as_str(), spec.port);
    let connect = client::connect(Arc::new(config), addr, handler);
    let mut handle: SshHandle = match tokio::time::timeout(CONNECT_TIMEOUT, connect).await {
        Err(_) => {
            return Err(Error::connection(format!(
                "Connection to {}:{} timed out",
                spec.host, spec.port
            )))
        }
        Ok(Ok(h)) => h,
        Ok(Err(e)) => {
            if let Some(issue) = issue.lock().unwrap().take() {
                return Err(issue);
            }
            return Err(Error::connection(format!(
                "Cannot connect to {}:{}: {e}",
                spec.host, spec.port
            )));
        }
    };

    let ok = match &spec.auth {
        SshAuth::Password { password } => {
            if password.is_empty() {
                return Err(auth_failed("A password is required"));
            }
            auth_password(&mut handle, &spec.username, password).await?
        }
        SshAuth::Key { path, passphrase } => {
            auth_key(&mut handle, &spec.username, path, passphrase.as_deref()).await?
        }
        SshAuth::Agent => auth_agent(&mut handle, &spec.username).await?,
    };
    if !ok {
        let _ = handle
            .disconnect(russh::Disconnect::ByApplication, "", "en")
            .await;
        return Err(auth_failed(format!(
            "Authentication failed for {}@{}",
            spec.username, spec.host
        )));
    }

    let label = format!("{}@{}", spec.username, spec.host);
    let channel = handle
        .channel_open_session()
        .await
        .map_err(|e| Error::connection(format!("Cannot open channel: {e}")))?;
    if channel.request_subsystem(true, "sftp").await.is_ok() {
        let cfg = SftpConfig {
            request_timeout_secs: 60,
            max_concurrent_reads: 32,
            max_concurrent_writes: 32,
            ..Default::default()
        };
        if let Ok(Ok(sftp)) = tokio::time::timeout(
            Duration::from_secs(5),
            SftpSession::new_with_config(channel.into_stream(), cfg),
        )
        .await
        {
            let home = sftp
                .canonicalize(".")
                .await
                .unwrap_or_else(|_| "/".to_string());
            return Ok(SshBackend::Sftp(Box::new(SftpBackend::new(
                sftp, handle, home, label,
            ))));
        }
    }

    tracing::info!("SFTP subsystem unavailable on {label}, falling back to SCP");
    let scp = ScpBackend::connect(handle, label).await?;
    Ok(SshBackend::Scp(scp))
}
