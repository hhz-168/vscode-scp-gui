//! Connection descriptions exchanged with the UI.

use serde::{Deserialize, Serialize};

fn ssh_port() -> u16 {
    22
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum SshAuth {
    Password {
        password: String,
    },
    Key {
        path: String,
        #[serde(default)]
        passphrase: Option<String>,
    },
    /// Use the running ssh-agent (OpenSSH agent / pageant / SSH_AUTH_SOCK).
    Agent,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SshSpec {
    pub host: String,
    #[serde(default = "ssh_port")]
    pub port: u16,
    pub username: String,
    pub auth: SshAuth,
    /// Fingerprint (`SHA256:...`) the user explicitly trusted for an unknown host.
    #[serde(default)]
    pub accept_host_key: Option<String>,
    /// Optional separate known_hosts file (defaults to `~/.ssh/known_hosts`).
    #[serde(default)]
    pub known_hosts: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DockerSpec {
    /// Container id or name.
    pub container: String,
    /// Docker daemon address (`unix:///var/run/docker.sock`, `tcp://host:2375`, `npipe://...`).
    /// `None` uses the local default / `DOCKER_HOST`.
    #[serde(default)]
    pub host: Option<String>,
    /// Run helper commands as this user inside the container.
    #[serde(default)]
    pub user: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConnSpec {
    Ssh(SshSpec),
    Docker(DockerSpec),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContainerInfo {
    pub id: String,
    pub name: String,
    pub image: String,
    /// `running`, `exited`, ...
    pub state: String,
    pub status: String,
}

/// A host from `~/.ssh/config` that can be offered as a profile template.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SshConfigHost {
    pub alias: String,
    pub host: String,
    pub port: u16,
    pub user: Option<String>,
    pub identity_file: Option<String>,
}
