//! Integration test against a loopback HTTP server standing in for a registry.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread::JoinHandle;
use std::time::Duration;

use slopguard::cache::CacheStore;
use slopguard::manifest::{Dependency, Ecosystem};
use slopguard::registry::{Cached, HttpRegistry, Registry, Source, Status};

/// Serve `count` requests: paths containing "real" answer 200, everything else 404.
fn spawn_mock(count: usize) -> (String, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    let handle = std::thread::spawn(move || {
        for stream in listener.incoming().take(count).flatten() {
            let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
            let mut request_line = String::new();
            if reader.read_line(&mut request_line).is_err() {
                continue;
            }
            loop {
                let mut header = String::new();
                match reader.read_line(&mut header) {
                    Ok(0) => break,
                    Ok(_) if header.trim().is_empty() => break,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            let mut stream = stream;
            if request_line.contains("real") {
                let body = "{\"ok\":true}";
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            } else {
                let response =
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(response.as_bytes());
            }
            let _ = stream.flush();
        }
    });
    (format!("http://{addr}"), handle)
}

fn dependency(name: &str) -> Dependency {
    Dependency {
        name: name.to_string(),
        requirement: "1.0".to_string(),
        ecosystem: Ecosystem::Cargo,
        dev: false,
        manifest: "Cargo.toml".to_string(),
    }
}

#[test]
fn distinguishes_real_from_hallucinated_packages() {
    let (base, server) = spawn_mock(2);
    let registry = HttpRegistry::with_base(base, Duration::from_secs(5)).expect("client");
    let real = registry.check(&dependency("real-crate")).expect("real");
    assert_eq!(real.status, Status::Exists);
    assert_eq!(real.source, Source::Network);
    let fake = registry
        .check(&dependency("hallucinated-crate"))
        .expect("fake");
    assert_eq!(fake.status, Status::Missing);
    server.join().expect("server thread");
}

#[test]
fn second_lookup_comes_from_cache() {
    let (base, server) = spawn_mock(1);
    let dir = tempfile::tempdir().expect("temp dir");
    let store = CacheStore::new(dir.path().to_path_buf(), Duration::from_secs(3600));
    let http = HttpRegistry::with_base(base, Duration::from_secs(5)).expect("client");
    let registry = Cached::new(http, store, false);
    let first = registry.check(&dependency("real-crate")).expect("first");
    assert_eq!(first.source, Source::Network);
    let second = registry.check(&dependency("real-crate")).expect("second");
    assert_eq!(second.source, Source::Cache);
    assert_eq!(second.status, Status::Exists);
    server.join().expect("server thread");
}

#[test]
fn offline_never_calls_the_network() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = CacheStore::new(dir.path().to_path_buf(), Duration::from_secs(3600));
    // Nothing listens on this port; a network attempt would fail loudly.
    let http =
        HttpRegistry::with_base("http://127.0.0.1:1", Duration::from_secs(1)).expect("client");
    let registry = Cached::new(http, store, true);
    let verdict = registry
        .check(&dependency("real-crate"))
        .expect("offline check");
    assert_eq!(verdict.status, Status::Unknown);
    assert_eq!(verdict.source, Source::Offline);
}
