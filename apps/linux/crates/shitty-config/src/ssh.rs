//! SSH host discovery and Teleport nodes, ported from
//! `lib/shitty/ssh_hosts.cpp`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SshHost {
    pub alias: String,
    pub host_name: String,
    pub user: String,
    pub port: String,
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\r')
}

fn key_is(key: &str, name: &str) -> bool {
    key.len() == name.len()
        && key.bytes().zip(name.bytes()).all(|(a, b)| a.to_ascii_lowercase() == b)
}

/// Words after a keyword: split at blanks, a double-quoted word kept whole.
fn words(rest: &str) -> Vec<String> {
    let b = rest.as_bytes();
    let mut p = 0;
    let mut out = vec![];
    while p < b.len() {
        while p < b.len() && is_space(b[p]) {
            p += 1;
        }
        if p >= b.len() {
            break;
        }
        if b[p] == b'"' {
            p += 1;
            let start = p;
            while p < b.len() && b[p] != b'"' {
                p += 1;
            }
            out.push(String::from_utf8_lossy(&b[start..p]).into_owned());
            if p < b.len() {
                p += 1;
            }
            continue;
        }
        let start = p;
        while p < b.len() && !is_space(b[p]) {
            p += 1;
        }
        out.push(String::from_utf8_lossy(&b[start..p]).into_owned());
    }
    out
}

fn pattern(name: &str) -> bool {
    name.bytes().any(|c| matches!(c, b'*' | b'?' | b'!'))
}

fn parse_hosts(text: &str, ssh_dir: &Path, depth: u32, out: &mut Vec<SshHost>) {
    let mut block: Vec<usize> = vec![];
    for line in text.split('\n') {
        let line = line.trim_start_matches(|c| c == ' ' || c == '\t' || c == '\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let key_end = line
            .find(|c| c == ' ' || c == '\t' || c == '\r' || c == '=')
            .unwrap_or(line.len());
        let key = &line[..key_end];
        let rest = line[key_end..].trim_start_matches(|c| c == ' ' || c == '\t' || c == '\r' || c == '=');
        let args = words(rest);
        if key_is(key, "host") {
            block.clear();
            for name in &args {
                if pattern(name) {
                    continue;
                }
                let index = match out.iter().position(|h| h.alias == *name) {
                    Some(i) => i,
                    None => {
                        out.push(SshHost { alias: name.clone(), ..Default::default() });
                        out.len() - 1
                    }
                };
                block.push(index);
            }
        } else if key_is(key, "match") {
            block.clear();
        } else if key_is(key, "include") {
            if depth < 8 {
                for name in &args {
                    if name.is_empty() {
                        continue;
                    }
                    let full = if name.starts_with('/') {
                        PathBuf::from(name)
                    } else if let Some(tail) = name.strip_prefix("~/") {
                        ssh_dir.join("../").join(tail)
                    } else {
                        ssh_dir.join(name)
                    };
                    if let Ok(paths) = glob::glob(&full.to_string_lossy()) {
                        for entry in paths.flatten() {
                            if let Ok(text) = fs::read_to_string(&entry) {
                                parse_hosts(&text, ssh_dir, depth + 1, out);
                            }
                        }
                    }
                }
            }
        } else if !args.is_empty() {
            let field = if key_is(key, "hostname") {
                Some(0)
            } else if key_is(key, "user") {
                Some(1)
            } else if key_is(key, "port") {
                Some(2)
            } else {
                None
            };
            if let Some(f) = field {
                for &index in &block {
                    let h = &mut out[index];
                    let slot = match f {
                        0 => &mut h.host_name,
                        1 => &mut h.user,
                        _ => &mut h.port,
                    };
                    if slot.is_empty() {
                        *slot = args[0].clone();
                    }
                }
            }
        }
    }
}

/// Parse an ssh config, recursing through `Include` globs (depth < 8).
pub fn ssh_config_hosts(text: &str, ssh_dir: &Path, depth: u32) -> Vec<SshHost> {
    let mut out = vec![];
    parse_hosts(text, ssh_dir, depth, &mut out);
    out
}

/// Read `home/.ssh/config` and parse it, includes starting at depth 1.
pub fn ssh_config_hosts_from_home(home: &Path) -> Vec<SshHost> {
    let dir = home.join(".ssh");
    let text = fs::read_to_string(dir.join("config")).unwrap_or_default();
    ssh_config_hosts(&text, &dir, 1)
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TeleportHost {
    pub hostname: String,
    pub address: String,
    pub labels: String,
}

/// Parse `tsh ls --format=json` output. Any parse error yields an empty
/// vec; entries without a hostname are skipped. Labels join as `k=v · k=v`.
pub fn teleport_hosts(json: &str) -> Vec<TeleportHost> {
    let values: Vec<serde_json::Value> = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(_) => return vec![],
    };
    let mut out = vec![];
    for v in values {
        let hostname = v["spec"]["hostname"].as_str().unwrap_or("");
        if hostname.is_empty() {
            continue;
        }
        let address = v["spec"]["addr"].as_str().unwrap_or("").to_string();
        let mut labels = vec![];
        if let Some(obj) = v["metadata"]["labels"].as_object() {
            for (k, val) in obj {
                if let Some(s) = val.as_str() {
                    labels.push(format!("{k}={s}"));
                }
            }
        }
        out.push(TeleportHost {
            hostname: hostname.to_string(),
            address,
            labels: labels.join(" · "),
        });
    }
    out
}

/// Run `tsh ls --format=json` with a timeout; missing tsh, timeout or broken
/// output all yield an empty vec.
pub async fn discover_teleport(timeout: Duration) -> Vec<TeleportHost> {
    let fut = tokio::process::Command::new("tsh")
        .args(["ls", "--format=json"])
        .output();
    match tokio::time::timeout(timeout, fut).await {
        Ok(Ok(out)) if out.status.success() => teleport_hosts(&String::from_utf8_lossy(&out.stdout)),
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_dedupe_and_first_value_wins() {
        let text = "Host alpha beta\n  HostName a.example\n  User root\nHost alpha\n  HostName second\n  Port 2222\nHost *.wild\n  HostName nope\nMatch host x\n  HostName ignored\n";
        let hosts = ssh_config_hosts(text, Path::new("/nonexistent"), 1);
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].alias, "alpha");
        assert_eq!(hosts[0].host_name, "a.example"); // first wins
        assert_eq!(hosts[0].user, "root");
        assert_eq!(hosts[0].port, "2222");
        assert_eq!(hosts[1].alias, "beta");
        assert_eq!(hosts[1].host_name, "a.example");
    }

    #[test]
    fn quoted_host_and_equals_separator() {
        let text = "Host \"two words\"\nHostName=quoted.example\n";
        let hosts = ssh_config_hosts(text, Path::new("/nonexistent"), 1);
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].alias, "two words");
        assert_eq!(hosts[0].host_name, "quoted.example");
    }

    #[test]
    fn include_glob_recursion() {
        let dir = std::env::temp_dir().join(format!("shitty-ssh-{}", std::process::id()));
        let ssh = dir.join(".ssh");
        fs::create_dir_all(ssh.join("conf.d")).unwrap();
        fs::write(ssh.join("conf.d/extra"), "Host included\n  HostName inc.example\n").unwrap();
        let text = "Host top\n  HostName top.example\nInclude conf.d/*\n";
        let hosts = ssh_config_hosts(text, &ssh, 1);
        assert!(hosts.iter().any(|h| h.alias == "top"));
        assert!(hosts.iter().any(|h| h.alias == "included" && h.host_name == "inc.example"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn teleport_parse_and_skip() {
        let json = r#"[
            {"spec":{"hostname":"node1","addr":"10.0.0.1:22"},"metadata":{"labels":{"env":"prod"}}},
            {"spec":{"addr":"no-hostname"}},
            {"spec":{"hostname":"node2","addr":"10.0.0.2:22"},"metadata":{"labels":{}}}
        ]"#;
        let hosts = teleport_hosts(json);
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].hostname, "node1");
        assert_eq!(hosts[0].address, "10.0.0.1:22");
        assert_eq!(hosts[0].labels, "env=prod");
        assert_eq!(hosts[1].labels, "");
        assert!(teleport_hosts("not json").is_empty());
        assert!(teleport_hosts("{}").is_empty()); // not an array
    }
}
