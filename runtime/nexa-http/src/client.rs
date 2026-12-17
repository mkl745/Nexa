//! Minimal HTTP/1.1 client (tests, health probes, interop).
//!
//! One request per connection (`Connection: close`): no pooling and no
//! redirect handling. That is enough to exercise the server honestly, and it is
//! what the sample application and the benchmarks use. A production HTTP client
//! (pooling, retries, TLS, HTTP/2) is out of scope for Phase 8.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::SocketAddr;
use std::time::Duration;

use nexa_net::{NetConfig, NetError, NetStack};

use crate::types::{Body, Headers, Method, Response, Status};

/// A blocking HTTP/1.1 client.
#[derive(Debug, Clone)]
pub struct HttpClient {
    net: NetStack,
    timeout: Duration,
}

impl HttpClient {
    /// Client with explicit deadlines.
    pub fn new(timeout: Duration) -> HttpClient {
        HttpClient {
            net: NetStack::new(NetConfig::default().with_timeouts(timeout, timeout, timeout)),
            timeout,
        }
    }

    /// Configured deadline.
    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// Builds a request from parts.
    pub fn request(
        &self,
        method: Method,
        addr: SocketAddr,
        path: &str,
        headers: &[(&str, &str)],
        body: Body,
    ) -> Result<Response, NetError> {
        let mut stream = self.net.connect(addr)?;
        let host = format!("{addr}");
        let mut head = format!(
            "{} {} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Length: {}\r\n",
            method,
            path,
            body.len()
        );
        for (name, value) in headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str("\r\n");
        stream
            .write_all(head.as_bytes())
            .map_err(|err| NetError::io("write request head", err))?;
        if !body.is_empty() {
            stream
                .write_all(body.as_bytes())
                .map_err(|err| NetError::io("write request body", err))?;
        }
        stream
            .flush()
            .map_err(|err| NetError::io("flush request", err))?;

        let mut reader = BufReader::new(stream);
        let mut status_line = String::new();
        reader
            .read_line(&mut status_line)
            .map_err(|err| NetError::io("read status line", err))?;
        if status_line.is_empty() {
            return Err(NetError::new(
                nexa_net::NetErrorKind::Closed,
                "server closed before sending a response",
            ));
        }
        let mut parts = status_line.split(' ');
        let version = parts.next().unwrap_or("");
        if !version.starts_with("HTTP/1.") {
            return Err(NetError::new(
                nexa_net::NetErrorKind::Other,
                format!("unexpected status line: {status_line:?}"),
            ));
        }
        let code: u16 = parts
            .next()
            .and_then(|token| token.parse().ok())
            .ok_or_else(|| NetError::new(nexa_net::NetErrorKind::Other, "malformed status code"))?;

        let mut headers_out = Headers::new();
        loop {
            let mut line = String::new();
            let read = reader
                .read_line(&mut line)
                .map_err(|err| NetError::io("read header", err))?;
            if read == 0 {
                return Err(NetError::new(
                    nexa_net::NetErrorKind::Closed,
                    "connection closed inside headers",
                ));
            }
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                break;
            }
            if let Some((name, value)) = trimmed.split_once(':') {
                headers_out.append(name.trim().to_string(), value.trim().to_string());
            }
        }

        // HEAD responses advertise the length a GET would return but carry no body.
        let body = if method == Method::Head {
            Body::empty()
        } else if let Some(length) = headers_out.get("content-length") {
            let length: usize = length
                .parse()
                .map_err(|_| NetError::new(nexa_net::NetErrorKind::Other, "bad Content-Length"))?;
            let mut buffer = vec![0u8; length];
            reader
                .read_exact(&mut buffer)
                .map_err(|err| NetError::io("read body", err))?;
            Body::from_bytes(buffer)
        } else {
            let mut buffer = Vec::new();
            reader
                .read_to_end(&mut buffer)
                .map_err(|err| NetError::io("read body", err))?;
            Body::from_bytes(buffer)
        };

        Ok(Response {
            status: Status::from_u16(code)
                .map_err(|err| NetError::new(nexa_net::NetErrorKind::Other, err.public_message))?,
            headers: headers_out,
            body,
        })
    }

    /// `GET`.
    pub fn get(&self, addr: SocketAddr, path: &str) -> Result<Response, NetError> {
        self.request(Method::Get, addr, path, &[], Body::empty())
    }

    /// `POST` with a JSON body.
    pub fn post_json(
        &self,
        addr: SocketAddr,
        path: &str,
        json: &str,
    ) -> Result<Response, NetError> {
        self.request(
            Method::Post,
            addr,
            path,
            &[("content-type", "application/json")],
            Body::from_text(json),
        )
    }

    /// `PUT` with a JSON body.
    pub fn put_json(&self, addr: SocketAddr, path: &str, json: &str) -> Result<Response, NetError> {
        self.request(
            Method::Put,
            addr,
            path,
            &[("content-type", "application/json")],
            Body::from_text(json),
        )
    }

    /// `DELETE`.
    pub fn delete(&self, addr: SocketAddr, path: &str) -> Result<Response, NetError> {
        self.request(Method::Delete, addr, path, &[], Body::empty())
    }

    /// Sends raw bytes and returns the raw response head (protocol tests).
    pub fn raw(&self, addr: SocketAddr, request: &[u8]) -> Result<String, NetError> {
        let mut stream = self.net.connect(addr)?;
        stream
            .write_all(request)
            .map_err(|err| NetError::io("write raw", err))?;
        stream
            .flush()
            .map_err(|err| NetError::io("flush raw", err))?;
        let mut response = String::new();
        stream
            .read_to_string(&mut response)
            .map_err(|err| NetError::io("read raw", err))?;
        Ok(response)
    }
}
