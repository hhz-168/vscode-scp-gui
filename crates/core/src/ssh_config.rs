//! Minimal `~/.ssh/config` reader: lists concrete `Host` entries with their basic settings.

use crate::spec::SshConfigHost;

fn expand_home(p: &str) -> String {
    if let Some(rest) = p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")) {
        if let Some(h) = dirs::home_dir() {
            return h.join(rest).to_string_lossy().into_owned();
        }
    }
    p.to_string()
}

/// Parse the text of an ssh_config file. Wildcard hosts (`*`, `?`, negations) are ignored.
pub fn parse(text: &str) -> Vec<SshConfigHost> {
    struct Block {
        aliases: Vec<String>,
        host: Option<String>,
        port: Option<u16>,
        user: Option<String>,
        identity: Option<String>,
    }
    let mut blocks: Vec<Block> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // "Key value" or "Key=value"
        let (key, val) = match line.split_once(|c: char| c.is_whitespace() || c == '=') {
            Some((k, v)) => (k.trim(), v.trim().trim_start_matches('=').trim()),
            None => continue,
        };
        let val = val.trim_matches('"');
        match key.to_ascii_lowercase().as_str() {
            "host" => blocks.push(Block {
                aliases: val.split_whitespace().map(str::to_string).collect(),
                host: None,
                port: None,
                user: None,
                identity: None,
            }),
            "match" => blocks.push(Block {
                aliases: vec![],
                host: None,
                port: None,
                user: None,
                identity: None,
            }),
            k => {
                let Some(b) = blocks.last_mut() else { continue };
                match k {
                    "hostname" if b.host.is_none() => b.host = Some(val.to_string()),
                    "port" if b.port.is_none() => b.port = val.parse().ok(),
                    "user" if b.user.is_none() => b.user = Some(val.to_string()),
                    "identityfile" if b.identity.is_none() => b.identity = Some(expand_home(val)),
                    _ => {}
                }
            }
        }
    }
    let mut out = Vec::new();
    for b in blocks {
        for a in &b.aliases {
            if a.contains(['*', '?', '!']) {
                continue;
            }
            out.push(SshConfigHost {
                alias: a.clone(),
                host: b.host.clone().unwrap_or_else(|| a.clone()),
                port: b.port.unwrap_or(22),
                user: b.user.clone(),
                identity_file: b.identity.clone(),
            });
        }
    }
    out
}

/// Read and parse `~/.ssh/config` (empty when missing).
pub fn load_default() -> Vec<SshConfigHost> {
    let Some(home) = dirs::home_dir() else {
        return vec![];
    };
    std::fs::read_to_string(home.join(".ssh").join("config"))
        .map(|t| parse(&t))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hosts() {
        let cfg = "\
# comment
Host web prod-web
    HostName 10.0.0.5
    User deploy
    Port 2222
    IdentityFile ~/.ssh/id_ed25519

Host *
    ServerAliveInterval 30

Host plain
";
        let h = parse(cfg);
        assert_eq!(h.len(), 3);
        assert_eq!(h[0].alias, "web");
        assert_eq!(h[0].host, "10.0.0.5");
        assert_eq!(h[0].port, 2222);
        assert_eq!(h[0].user.as_deref(), Some("deploy"));
        assert!(h[0]
            .identity_file
            .as_deref()
            .unwrap()
            .ends_with("id_ed25519"));
        assert_eq!(h[1].alias, "prod-web");
        assert_eq!(h[2].host, "plain");
        assert_eq!(h[2].port, 22);
    }
}
