//! IGV's port protocol, for the tools and web links that drive IGV through it.
//!
//! IGV listens on a port for two things: lines of its batch language over a plain socket
//! (answered `OK` or `ERROR …`), and the HTTP links `/load`, `/goto` and `/execute` that web
//! pages use to open data in a running IGV. With `--igv-port <port>` RGV answers both. Each
//! command is read as a line of an IGV batch script and run as the automation command it
//! stands for, by the same executor as every other batch.
//!
//! **What is different from IGV, on purpose.** It is off unless asked for. It listens on the
//! loopback interface only. An HTTP request that names a host other than this machine is
//! refused, and so is one sent by a web page (one with an `Origin`) unless that origin was
//! allowed with `--igv-port-origin`: IGV answers any page, which lets any site you visit load
//! files into it. The protocol itself has no authentication, which is why RGV's own control
//! service remains the interface to prefer.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::Duration;

use rgv_automation::{AutomationCommandStatus, AutomationRunReport};

use crate::control_service::ControlRequest;

/// How long a command may run before its sender is told it failed.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(600);
/// The longest line or request head read.
const MAXIMUM_LINE_BYTES: u64 = 64 * 1024;

pub(crate) struct IgvPortService {
    address: SocketAddr,
    requests: Receiver<ControlRequest>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

/// `%41` and `+` as a URL's query writes them.
pub(crate) fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => decoded.push(b' '),
            b'%' if index + 2 < bytes.len() && text.is_char_boundary(index + 3) => {
                match u8::from_str_radix(&text[index + 1..index + 3], 16) {
                    Ok(byte) => {
                        decoded.push(byte);
                        index += 2;
                    }
                    Err(_) => decoded.push(b'%'),
                }
            }
            byte => decoded.push(byte),
        }
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// The script lines an IGV HTTP link stands for: `/load?file=…&locus=…`, `/goto?locus=…`,
/// `/execute?command=…`.
///
/// # Errors
/// When the path is not one of IGV's, or a link lacks what it needs.
pub(crate) fn http_link_script(target: &str) -> Result<String, String> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let parameter = |name: &str| {
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| percent_decoded(value))
            .filter(|value| !value.trim().is_empty())
    };
    // A value goes into a script line whole, so it cannot bring a second command with it.
    let single = |value: String| {
        if value.contains(['\n', '\r']) {
            Err("a link's values cannot hold line breaks".to_owned())
        } else {
            Ok(value)
        }
    };
    match path.trim_end_matches('/') {
        "/load" => {
            let file = single(parameter("file").ok_or("`/load` needs file=")?)?;
            let mut script = String::new();
            if let Some(genome) = parameter("genome") {
                script.push_str(&format!("genome {}\n", single(genome)?));
            }
            // `merge=false` is IGV's "start afresh".
            if parameter("merge").is_some_and(|merge| merge.eq_ignore_ascii_case("false")) {
                script.push_str("new\n");
            }
            script.push_str(&format!("load \"{file}\""));
            if let Some(name) = parameter("name") {
                script.push_str(&format!(" name={}", single(name)?.replace(' ', "%20")));
            }
            script.push('\n');
            if let Some(locus) = parameter("locus") {
                script.push_str(&format!("goto {}\n", single(locus)?));
            }
            Ok(script)
        }
        "/goto" => Ok(format!(
            "goto {}\n",
            single(parameter("locus").ok_or("`/goto` needs locus=")?)?
        )),
        "/execute" => Ok(format!(
            "{}\n",
            single(parameter("command").ok_or("`/execute` needs command=")?)?
        )),
        other => Err(format!(
            "{other} is not one of IGV's links (/load, /goto, /execute)"
        )),
    }
}

/// Whether an HTTP `Host` header names this machine's loopback interface.
fn host_is_loopback(host: &str) -> bool {
    let host = host.trim();
    let name = host
        .rsplit_once(':')
        .filter(|(_, port)| port.bytes().all(|byte| byte.is_ascii_digit()))
        .map_or(host, |(name, _)| name);
    matches!(name, "127.0.0.1" | "localhost" | "[::1]")
}

/// What an IGV client is told about a finished command: `OK`, or `ERROR` and why.
pub(crate) fn protocol_reply(report: &AutomationRunReport) -> String {
    if report.succeeded {
        return "OK".to_owned();
    }
    let reason = report
        .results
        .iter()
        .find(|result| result.status == AutomationCommandStatus::Failed)
        .map_or("the command failed", |result| result.message.as_str());
    format!("ERROR {}", reason.replace(['\n', '\r'], " "))
}

/// Runs `script` in the window and waits for the outcome, as the protocol's reply.
fn run_script(script: &str, requests: &SyncSender<ControlRequest>, stop: &AtomicBool) -> String {
    let batch = match rgv_automation::igv_batch::igv_batch_commands(script) {
        Ok(batch) if batch.commands.is_empty() => return "OK".to_owned(),
        Ok(batch) => batch,
        Err(error) => return format!("ERROR {error}"),
    };
    // IGV answers `echo` with the word itself.
    let echo = matches!(
        batch.commands.as_slice(),
        [rgv_automation::AutomationCommand::Igv {
            statement: rgv_automation::igv_batch::IgvStatement::Echo,
            ..
        }]
    );
    let (reply, outcome) = sync_channel(1);
    let cancelled = Arc::new(AtomicBool::new(false));
    if requests
        .send(ControlRequest {
            batch,
            reply,
            cancelled: Arc::clone(&cancelled),
        })
        .is_err()
    {
        return "ERROR the viewer is closing".to_owned();
    }
    let waited = std::time::Instant::now();
    loop {
        match outcome.recv_timeout(Duration::from_millis(200)) {
            Ok(report) if echo && report.succeeded => return "echo".to_owned(),
            Ok(report) => return protocol_reply(&report),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return "ERROR the viewer stopped before the command finished".to_owned();
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if stop.load(Ordering::Acquire) || waited.elapsed() > COMMAND_TIMEOUT {
                    cancelled.store(true, Ordering::Release);
                    return "ERROR the command did not finish in time".to_owned();
                }
            }
        }
    }
}

fn respond_http(stream: &mut TcpStream, status: &str, body: &str, allow_origin: Option<&str>) {
    let cors = allow_origin.map_or_else(String::new, |origin| {
        format!("Access-Control-Allow-Origin: {origin}\r\nVary: Origin\r\n")
    });
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\n{cors}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.flush();
}

/// Serves one connection: an HTTP link, or batch lines until the client hangs up.
fn serve_connection(
    stream: TcpStream,
    requests: &SyncSender<ControlRequest>,
    allowed_origins: &[String],
    stop: &AtomicBool,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream.take(MAXIMUM_LINE_BYTES * 64));
    let mut first = true;
    loop {
        if stop.load(Ordering::Acquire) {
            return;
        }
        let mut line = String::new();
        match reader
            .by_ref()
            .take(MAXIMUM_LINE_BYTES)
            .read_line(&mut line)
        {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let text = line.trim_end_matches(['\r', '\n']);
        if first && text.starts_with("GET ") {
            // An HTTP link: its head is read to the blank line, for Host and Origin.
            let target = text.split_whitespace().nth(1).unwrap_or("/").to_owned();
            let (mut host, mut origin) = (None, None);
            loop {
                let mut header = String::new();
                match reader
                    .by_ref()
                    .take(MAXIMUM_LINE_BYTES)
                    .read_line(&mut header)
                {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let header = header.trim_end_matches(['\r', '\n']);
                if header.is_empty() {
                    break;
                }
                if let Some((name, value)) = header.split_once(':') {
                    if name.eq_ignore_ascii_case("host") {
                        host = Some(value.trim().to_owned());
                    } else if name.eq_ignore_ascii_case("origin") {
                        origin = Some(value.trim().to_owned());
                    }
                }
            }
            if !host.as_deref().is_some_and(host_is_loopback) {
                respond_http(&mut writer, "403 Forbidden", "ERROR not this machine", None);
                return;
            }
            // A web page says where it is from; only the pages allowed may drive the viewer.
            let allowed = match &origin {
                None => None,
                Some(origin) if allowed_origins.iter().any(|allowed| allowed == origin) => {
                    Some(origin.as_str())
                }
                Some(origin) => {
                    respond_http(
                        &mut writer,
                        "403 Forbidden",
                        &format!(
                            "ERROR {origin} is not allowed to drive RGV; start it with \
                             --igv-port-origin {origin}"
                        ),
                        None,
                    );
                    return;
                }
            };
            let reply = match http_link_script(&target) {
                Ok(script) => run_script(&script, requests, stop),
                Err(error) => format!("ERROR {error}"),
            };
            respond_http(&mut writer, "200 OK", &reply, allowed);
            return;
        }
        first = false;
        if text.trim().is_empty() {
            continue;
        }
        let reply = run_script(text, requests, stop);
        if writeln!(writer, "{reply}").is_err() || writer.flush().is_err() {
            return;
        }
        if text.trim().eq_ignore_ascii_case("exit") {
            return;
        }
    }
}

impl IgvPortService {
    /// Listens for IGV's port protocol on the loopback interface.
    ///
    /// # Errors
    /// When the port cannot be bound.
    pub(crate) fn start(port: u16, allowed_origins: Vec<String>) -> Result<Self, String> {
        let listener =
            TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)).map_err(|error| {
                format!("could not listen for IGV commands on port {port}: {error}")
            })?;
        let address = listener
            .local_addr()
            .map_err(|error| format!("could not inspect the IGV port: {error}"))?;
        if !address.ip().is_loopback() {
            return Err("the IGV port refused a non-loopback listener".to_owned());
        }
        listener
            .set_nonblocking(true)
            .map_err(|error| format!("could not prepare the IGV port: {error}"))?;
        let (request_sender, requests) = sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker = std::thread::Builder::new()
            .name("rgv-igv-port".to_owned())
            .spawn(move || {
                // One client at a time, as the commands themselves run one at a time.
                while !worker_stop.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, peer)) if peer.ip().is_loopback() => {
                            let _ = stream.set_nonblocking(false);
                            serve_connection(
                                stream,
                                &request_sender,
                                &allowed_origins,
                                &worker_stop,
                            );
                        }
                        Ok(_) => {}
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                        Err(_) => std::thread::sleep(Duration::from_millis(200)),
                    }
                }
            })
            .map_err(|error| format!("could not start the IGV port: {error}"))?;
        Ok(Self {
            address,
            requests,
            stop,
            worker: Some(worker),
        })
    }

    pub(crate) const fn address(&self) -> SocketAddr {
        self.address
    }

    pub(crate) fn try_request(&self) -> Option<ControlRequest> {
        self.requests.try_recv().ok()
    }
}

impl Drop for IgvPortService {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_become_the_script_lines_they_stand_for() {
        assert_eq!(
            http_link_script("/load?file=https%3A%2F%2Fexample.org%2Fa.bam&locus=chr1%3A100-200")
                .unwrap(),
            "load \"https://example.org/a.bam\"\ngoto chr1:100-200\n"
        );
        assert_eq!(
            http_link_script("/load?file=/data/my+reads.bam&genome=hg38&merge=false&name=My+reads")
                .unwrap(),
            "genome hg38\nnew\nload \"/data/my reads.bam\" name=My%20reads\n"
        );
        assert_eq!(
            http_link_script("/goto?locus=BRCA1").unwrap(),
            "goto BRCA1\n"
        );
        assert_eq!(
            http_link_script("/execute?command=sort+position").unwrap(),
            "sort position\n"
        );
        assert!(http_link_script("/load").is_err());
        assert!(http_link_script("/shutdown").is_err());
        // A value cannot smuggle a second command in on its own line.
        assert!(http_link_script("/goto?locus=chr1%0Aexit").is_err());
    }

    #[test]
    fn a_host_is_this_machine_or_it_is_refused() {
        for host in [
            "127.0.0.1:60151",
            "localhost:60151",
            "localhost",
            "[::1]:8080",
        ] {
            assert!(host_is_loopback(host), "{host}");
        }
        for host in [
            "example.org",
            "evil.localhost.example.org:60151",
            "192.168.1.5:60151",
        ] {
            assert!(!host_is_loopback(host), "{host}");
        }
    }

    #[test]
    fn percent_encoding_is_undone() {
        assert_eq!(percent_decoded("a%20b+c%3A1"), "a b c:1");
        assert_eq!(percent_decoded("100%"), "100%");
        assert_eq!(percent_decoded("%zz"), "%zz");
    }
}
