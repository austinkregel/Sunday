//! Sending a diagnostics report to the person's server (docs/decisions.md D51). The guard has it
//! written, because that takes root; Home sends it, because Home has the session.

use std::fs::{self, File};
use std::io;
use std::path::Path;

use flate2::Compression;
use flate2::write::GzEncoder;

use crate::server::{ListError, Server};

/// Takes the report away from there and sends it. Returns the name the server keeps it under.
pub fn send(server: &Server, session: &str, path: &Path) -> Result<String, ListError> {
    let report = take(path).map_err(|e| ListError::Failed(format!("{}: {e}", path.display())))?;
    log::info!("sending a report of {} bytes, compressed", report.len());
    server.send_report(session, &report)
}

/// Compresses it. The file takes up memory, and holds the logs: it goes, sent or not.
fn take(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    fs::remove_file(path)?;
    let mut to = GzEncoder::new(Vec::new(), Compression::default());
    io::copy(&mut file, &mut to)?;
    to.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temporary_directory;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::thread::{self, JoinHandle};

    /// A server that answers one request. What it was sent comes back: the first line and the
    /// headers, and the body.
    fn server(answer: &'static str) -> (Server, JoinHandle<(String, Vec<u8>)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Server::parse(&format!("http://localhost:{}", listener.local_addr().unwrap().port())).unwrap();
        let heard = thread::spawn(move || {
            let mut reader = BufReader::new(listener.accept().unwrap().0);
            let mut head = String::new();
            while !head.ends_with("\r\n\r\n") {
                assert_ne!(reader.read_line(&mut head).unwrap(), 0);
            }
            let head = head.to_lowercase();
            let length = head.lines().find_map(|line| line.strip_prefix("content-length: ")).unwrap().parse().unwrap();
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            reader.into_inner().write_all(answer.as_bytes()).unwrap();
            (head, body)
        });
        (server, heard)
    }

    #[test]
    fn it_arrives_whole_and_is_gone_here() {
        let path = temporary_directory("report-sent").join("report.txt");
        let words = "a line of the log\n".repeat(100_000);
        fs::write(&path, &words).unwrap();
        let (server, heard) = server("HTTP/1.1 201 Created\r\nContent-Length: 30\r\nConnection: close\r\n\r\n{\"name\":\"report-1.txt.gz\"}    ");
        assert_eq!(send(&server, "cookie", &path), Ok("report-1.txt.gz".to_owned()));
        assert!(!path.exists());
        let (head, body) = heard.join().unwrap();
        assert!(head.starts_with("post /api/device-reports http/1.1"), "{head}");
        assert!(head.contains("cookie: session=cookie\r\n") && head.contains("content-type: application/gzip\r\n"), "{head}");
        let mut read = String::new();
        flate2::read::GzDecoder::new(&body[..]).read_to_string(&mut read).unwrap();
        assert_eq!(read, words);
    }

    #[test]
    fn it_says_why_not() {
        let directory = temporary_directory("report-refused");
        for (answer, why) in [
            ("HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", ListError::SignedOut),
            (
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                ListError::Failed("the server doesn't take reports yet; it needs a newer compute-agent-server".into()),
            ),
            ("HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", ListError::Failed("the server answered 503".into())),
        ] {
            let path = directory.join("report.txt");
            fs::write(&path, "log").unwrap();
            let (server, heard) = server(answer);
            assert_eq!(send(&server, "cookie", &path), Err(why));
            assert!(!path.exists());
            heard.join().unwrap();
        }
        let missing = send(&Server::parse("http://localhost:1").unwrap(), "cookie", &directory.join("report.txt"));
        assert!(matches!(missing, Err(ListError::Failed(why)) if why.contains("report.txt")));
    }
}
