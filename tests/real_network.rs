//! Real network transport tests: a local HTTPS smart-HTTP server (git
//! http-backend behind TLS with a verified certificate) and a local OpenSSH
//! server. Nothing is mocked; when the required system tools are not
//! installed the affected test reports a skip instead of claiming success.

mod common;

use common::Env;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn tool_exists(tool: &str) -> bool {
    Command::new(tool)
        .arg("-?")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
}

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().unwrap().port()
}

fn wait_for_port(port: u16, child: &mut Child) -> bool {
    for _ in 0..150 {
        if let Ok(Some(_)) = child.try_wait() {
            return false;
        }
        if TcpStream::connect_timeout(
            &format!("127.0.0.1:{port}").parse().unwrap(),
            Duration::from_millis(100),
        )
        .is_ok()
        {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn run_checked(cmd: &mut Command, what: &str) -> std::process::Output {
    let out = cmd.output().unwrap_or_else(|e| panic!("run {what}: {e}"));
    assert!(
        out.status.success(),
        "{what} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

const HTTPS_SERVER: &str = r#"
import http.server, ssl, subprocess, os, sys
class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def do_GET(self): self.cgi()
    def do_POST(self): self.cgi()
    def cgi(self):
        if 'chunked' in (self.headers.get('Transfer-Encoding', '') or '').lower():
            # libgit2 streams pushes with chunked transfer encoding.
            chunks = []
            while True:
                line = self.rfile.readline().strip()
                size = int(line.split(b';', 1)[0], 16)
                if size == 0:
                    while True:
                        trailer = self.rfile.readline()
                        if trailer in (b'\r\n', b'\n', b''):
                            break
                    break
                chunks.append(self.rfile.read(size))
                self.rfile.read(2)
            body = b''.join(chunks)
            length = len(body)
        else:
            length = int(self.headers.get('Content-Length', '0') or 0)
            body = self.rfile.read(length) if length else b''
        env = os.environ.copy()
        env.update({
            'GIT_PROJECT_ROOT': self.server.root,
            'GIT_HTTP_EXPORT_ALL': '1',
            'PATH_INFO': self.path.split('?', 1)[0],
            'QUERY_STRING': self.path.split('?', 1)[1] if '?' in self.path else '',
            'REQUEST_METHOD': self.command,
            'CONTENT_TYPE': self.headers.get('Content-Type', ''),
            'CONTENT_LENGTH': str(length),
            'REMOTE_USER': 'tester',
            'REMOTE_ADDR': '127.0.0.1',
            'GATEWAY_INTERFACE': 'CGI/1.1',
            'SERVER_PROTOCOL': 'HTTP/1.1',
        })
        proto = self.headers.get('Git-Protocol')
        if proto:
            env['HTTP_GIT_PROTOCOL'] = proto
        p = subprocess.run(['git', 'http-backend'], input=body, env=env, stdout=subprocess.PIPE)
        out = p.stdout
        head, sep, rest = out.partition(b'\r\n\r\n')
        if not sep:
            head, sep, rest = out.partition(b'\n\n')
        status = 200
        headers = []
        for line in head.decode('latin1').splitlines():
            if ':' not in line:
                continue
            k, v = line.split(':', 1)
            if k.lower() == 'status':
                status = int(v.strip().split(' ')[0])
            else:
                headers.append((k.strip(), v.strip()))
        self.send_response(status)
        for k, v in headers:
            self.send_header(k, v)
        self.send_header('Content-Length', str(len(rest)))
        self.end_headers()
        if self.command != 'HEAD':
            self.wfile.write(rest)
    def log_message(self, *args):
        pass
port = int(sys.argv[1]); root = sys.argv[2]; cert = sys.argv[3]; key = sys.argv[4]
srv = http.server.ThreadingHTTPServer(('127.0.0.1', port), Handler)
srv.root = root
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(cert, key)
srv.socket = ctx.wrap_socket(srv.socket, server_side=True)
srv.serve_forever()
"#;

#[test]
fn real_https_clone_push_pull_with_verified_certificate() {
    if !tool_exists("python3") || !tool_exists("openssl") || !tool_exists("git") {
        eprintln!("skipping real HTTPS test: python3, openssl or git is not installed");
        return;
    }
    let exec_path = String::from_utf8_lossy(
        &Command::new("git")
            .arg("--exec-path")
            .output()
            .unwrap()
            .stdout,
    )
    .trim()
    .to_string();
    if !Path::new(&exec_path).join("git-http-backend").is_file() {
        eprintln!("skipping real HTTPS test: git-http-backend is not installed");
        return;
    }

    let env = Env::new();
    let bare = env.root.path().join("repo.git");
    run_checked(
        Command::new("git")
            .args(["init", "--bare", "-q", "-b", "main"])
            .arg(&bare),
        "git init --bare",
    );
    run_checked(
        Command::new("git")
            .arg("-C")
            .arg(&bare)
            .args(["config", "http.receivepack", "true"]),
        "enable receive-pack",
    );

    let key = env.root.path().join("server.key");
    let cert = env.root.path().join("server.crt");
    let out = Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-keyout",
            key.to_str().unwrap(),
            "-out",
            cert.to_str().unwrap(),
            "-days",
            "1",
            "-subj",
            "/CN=127.0.0.1",
            "-addext",
            "subjectAltName=IP:127.0.0.1",
        ])
        .output();
    match out {
        Ok(o) if o.status.success() => {}
        _ => {
            eprintln!("skipping real HTTPS test: openssl could not generate a test certificate");
            return;
        }
    }

    let script = env.root.path().join("https_server.py");
    std::fs::write(&script, HTTPS_SERVER).unwrap();
    let port = free_port();
    let child = Command::new("python3")
        .arg(&script)
        .arg(port.to_string())
        .arg(env.root.path())
        .arg(&cert)
        .arg(&key)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn HTTPS server");
    let mut server = ChildGuard(child);
    if !wait_for_port(port, &mut server.0) {
        eprintln!("skipping real HTTPS test: local HTTPS server did not start");
        return;
    }
    let url = format!("https://127.0.0.1:{port}/repo.git");
    let cert_s = cert.to_str().unwrap().to_string();
    let ssl_env: Vec<(&str, &str)> = vec![("SSL_CERT_FILE", cert_s.as_str())];

    // Without the test CA, certificate verification must fail as an auth error.
    let clone_bad = env.kit_in_env(
        env.root.path(),
        &["clone", &url, env.root.path().join("bad").to_str().unwrap()],
        &[],
    );
    assert_eq!(
        clone_bad.status.code(),
        Some(5),
        "untrusted certificate should fail with Auth (5)\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&clone_bad.stdout),
        String::from_utf8_lossy(&clone_bad.stderr)
    );

    let cloned = env.root.path().join("cloned");
    let out = env.kit_in_env(
        env.root.path(),
        &["clone", &url, cloned.to_str().unwrap()],
        &ssl_env,
    );
    assert!(
        out.status.success(),
        "HTTPS clone failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    env.set_identity(&cloned);
    env.write_in(&cloned, "a.txt", "from https\n");
    for args in [vec!["add", "."], vec!["commit", "-m", "https commit"]] {
        let out = env.kit_in(&cloned, &args);
        assert!(
            out.status.success(),
            "kit {args:?} failed\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let out = env.kit_in_env(&cloned, &["push", "-u", "origin", "main"], &ssl_env);
    assert!(
        out.status.success(),
        "HTTPS push failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let bare_head = String::from_utf8_lossy(
        &Command::new("git")
            .arg("-C")
            .arg(&bare)
            .args(["log", "-1", "--format=%s", "main"])
            .output()
            .unwrap()
            .stdout,
    )
    .trim()
    .to_string();
    assert_eq!(bare_head, "https commit");

    // A second clone receives the pushed commit, and fetch/pull work over TLS.
    let second = env.root.path().join("second");
    let out = env.kit_in_env(
        env.root.path(),
        &["clone", &url, second.to_str().unwrap()],
        &ssl_env,
    );
    assert!(
        out.status.success(),
        "second HTTPS clone failed\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(second.join("a.txt")).unwrap(),
        "from https\n"
    );
    env.set_identity(&second);
    env.write_in(&second, "b.txt", "second\n");
    for args in [
        vec!["add", "."],
        vec!["commit", "-m", "second https commit"],
    ] {
        let out = env.kit_in(&second, &args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let out = env.kit_in_env(&second, &["push"], &ssl_env);
    assert!(
        out.status.success(),
        "HTTPS push 2 failed\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = env.kit_in_env(&cloned, &["pull"], &ssl_env);
    assert!(
        out.status.success(),
        "HTTPS pull failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(cloned.join("b.txt")).unwrap(),
        "second\n"
    );
    let out = env.kit_in_env(&cloned, &["fetch"], &ssl_env);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn current_user() -> String {
    let out = Command::new("id").arg("-un").output().expect("id -un");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn real_ssh_clone_push_pull_with_explicit_key() {
    let sshd = ["/usr/bin/sshd", "/usr/sbin/sshd"]
        .into_iter()
        .find(|p| Path::new(p).is_file());
    let Some(sshd) = sshd else {
        eprintln!("skipping real SSH test: sshd is not installed");
        return;
    };
    if !tool_exists("ssh-keygen") || !tool_exists("ssh-keyscan") || !tool_exists("git") {
        eprintln!("skipping real SSH test: ssh-keygen/ssh-keyscan/git is not installed");
        return;
    }

    let env = Env::new();
    env.init_repo();
    env.write("a.txt", "ssh seed\n");
    env.commit_all("ssh seed commit");
    let bare = env.bare_remote("ssh-remote", "main");
    let ssh_dir = env.root.path().join("sshd");
    std::fs::create_dir_all(&ssh_dir).unwrap();
    let host_key = ssh_dir.join("host_ed25519");
    let client_key = ssh_dir.join("client_ed25519");
    let bad_key = ssh_dir.join("bad_ed25519");
    for (key, what) in [
        (&host_key, "host key"),
        (&client_key, "client key"),
        (&bad_key, "bad key"),
    ] {
        let out = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(key)
            .output()
            .expect("ssh-keygen");
        assert!(
            out.status.success(),
            "ssh-keygen {what}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let auth_keys = ssh_dir.join("authorized_keys");
    let client_pub = PathBuf::from(format!("{}.pub", client_key.display()));
    std::fs::copy(&client_pub, &auth_keys).unwrap();
    let config = ssh_dir.join("sshd_config");
    let port = free_port();
    std::fs::write(
        &config,
        format!(
            "Port {port}\n\
             ListenAddress 127.0.0.1\n\
             HostKey {}\n\
             PidFile {}\n\
             AuthorizedKeysFile {}\n\
             StrictModes no\n\
             PubkeyAuthentication yes\n\
             PasswordAuthentication no\n\
             KbdInteractiveAuthentication no\n\
             UsePAM no\n\
             PermitRootLogin no\n\
             AllowUsers {}\n\
             LogLevel ERROR\n",
            host_key.display(),
            ssh_dir.join("sshd.pid").display(),
            auth_keys.display(),
            current_user()
        ),
    )
    .unwrap();
    let child = Command::new(sshd)
        .args(["-D", "-e", "-f"])
        .arg(&config)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn sshd");
    let mut server = ChildGuard(child);
    if !wait_for_port(port, &mut server.0) {
        eprintln!("skipping real SSH test: sshd could not start in this environment");
        return;
    }

    let ssh_home = env.home.path().join(".ssh");
    std::fs::create_dir_all(&ssh_home).unwrap();
    let keyscan = Command::new("ssh-keyscan")
        .args(["-p", &port.to_string(), "-t", "ed25519", "127.0.0.1"])
        .env("HOME", env.home.path())
        .output()
        .expect("ssh-keyscan");
    let known = String::from_utf8_lossy(&keyscan.stdout).to_string();
    assert!(
        known.contains("[127.0.0.1]"),
        "ssh-keyscan failed: {}",
        String::from_utf8_lossy(&keyscan.stderr)
    );
    std::fs::write(ssh_home.join("known_hosts"), known).unwrap();

    let user = current_user();
    let url = format!("ssh://{user}@127.0.0.1:{port}{}", bare.to_str().unwrap());
    let key_s = client_key.to_str().unwrap().to_string();
    let bad_s = bad_key.to_str().unwrap().to_string();
    let key_env = vec![("KIT_SSH_KEY", key_s.as_str()), ("SSH_AUTH_SOCK", "")];

    let out = env.kit_env(&["remote", "add", "origin", &url], &key_env);
    assert!(
        out.status.success(),
        "remote add failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = env.kit_env(&["push", "-u", "origin", "main"], &key_env);
    assert!(
        out.status.success(),
        "SSH push failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let bare_head = String::from_utf8_lossy(
        &Command::new("git")
            .arg("--git-dir")
            .arg(&bare)
            .args(["rev-parse", "refs/heads/main"])
            .output()
            .unwrap()
            .stdout,
    )
    .trim()
    .to_string();
    let local_head = env.git(&["rev-parse", "HEAD"]).trim().to_string();
    assert_eq!(bare_head, local_head);

    let cloned = env.root.path().join("ssh-clone");
    let out = env.kit_in_env(
        env.root.path(),
        &["clone", &url, cloned.to_str().unwrap()],
        &key_env,
    );
    assert!(
        out.status.success(),
        "SSH clone failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(cloned.join("a.txt")).unwrap(),
        "ssh seed\n"
    );
    env.set_identity(&cloned);
    env.write_in(&cloned, "b.txt", "from ssh clone\n");
    for args in [vec!["add", "."], vec!["commit", "-m", "ssh clone commit"]] {
        let out = env.kit_in(&cloned, &args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let out = env.kit_in_env(&cloned, &["push", "-u", "origin", "main"], &key_env);
    assert!(
        out.status.success(),
        "SSH push from clone failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let out = env.kit_env(&["pull"], &key_env);
    assert!(
        out.status.success(),
        "SSH pull failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(env.read("b.txt"), "from ssh clone\n");
    let out = env.kit_env(&["fetch"], &key_env);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // A rejected key must fail promptly with Auth (exit 5), not retry forever.
    let bad_dest = env.root.path().join("ssh-bad");
    let bad_out = env.kit_in_env(
        env.root.path(),
        &["clone", &url, bad_dest.to_str().unwrap()],
        &[("KIT_SSH_KEY", bad_s.as_str()), ("SSH_AUTH_SOCK", "")],
    );
    assert_eq!(
        bad_out.status.code(),
        Some(5),
        "rejected SSH key should fail with Auth (5)\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&bad_out.stdout),
        String::from_utf8_lossy(&bad_out.stderr)
    );
    let stderr = String::from_utf8_lossy(&bad_out.stderr);
    assert!(stderr.to_ascii_lowercase().contains("ssh"), "{stderr}");
}

// Keep unused imports quiet on platforms where a helper is compiled out.
#[allow(dead_code)]
fn _unused(_: &mut dyn Read, _: &mut dyn Write, _: PathBuf) {}
