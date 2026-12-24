//! Whether a running server works, for the health check of a container.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use anyhow::{Context as _, ensure};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpStream,
    time::timeout,
};

use crate::{api::Cookies, token::SessionToken};

/// Shorter than what Docker waits for, so that the reason is told. A server without its database takes
/// longer to answer, because it hopes that it comes back.
const PATIENCE: Duration = Duration::from_secs(5);

/// Asks the server that listens on this address of the same computer who is logged in, with a session that
/// does not exist. It has to look for that in the database, so the right answer means that both work.
/// There is no endpoint for this, which strangers could use too.
pub async fn check(listen: SocketAddr, insecure_cookies: bool) -> anyhow::Result<()> {
    let answer = timeout(PATIENCE, ask(listen, insecure_cookies)).await;
    let answer = answer.context("no answer in time, maybe because the database is away")??;
    let status = answer.split(' ').nth(1).unwrap_or_default();
    ensure!(
        answer.starts_with("HTTP/1.1 ") && status == "401",
        "unexpected answer {status:?}"
    );
    Ok(())
}

/// Returns the beginning of the answer.
async fn ask(listen: SocketAddr, insecure: bool) -> anyhow::Result<String> {
    let address: IpAddr = match listen.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(ip) if ip.is_unspecified() => Ipv6Addr::LOCALHOST.into(),
        ip => ip,
    };
    let mut stream = TcpStream::connect((address, listen.port()))
        .await
        .context("cannot connect to the server")?;
    let cookie = Cookies { insecure }.name();
    let session = SessionToken::generate()?;
    let request = format!(
        "GET /api/v1/account HTTP/1.1\r\nHost: localhost\r\nCookie: {cookie}={}\r\n\
         Connection: close\r\n\r\n",
        session.expose()
    );
    stream.write_all(request.as_bytes()).await?;
    let mut answer = Vec::new();
    stream.take(1024).read_to_end(&mut answer).await?;
    Ok(String::from_utf8_lossy(&answer).into_owned())
}
