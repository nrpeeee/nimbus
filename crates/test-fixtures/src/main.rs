//! `nimbus-mock-provider [--port 7878] [--lan] [--media path/to/sample.mp4] [--idp 7879]`
//!
//! `--lan` listens on every interface and advertises this machine's LAN
//! address, so an Android TV or phone on the same network can use it.
//!
//! `--idp PORT` also starts the test identity provider (for trying the sync
//! server locally; never use it for real accounts).

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::PathBuf;

/// The address this machine uses to reach the LAN. Connecting a UDP socket
/// sends nothing; it only asks the OS which interface it would route through.
fn lan_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    s.local_addr().ok().map(|a| a.ip()).filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let mut port: u16 = 7878;
    let mut lan = false;
    let mut public: Option<IpAddr> = None;
    let mut idp: Option<u16> = None;
    let mut media = nimbus_test_fixtures::default_media_path();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => port = args.next().and_then(|p| p.parse().ok()).unwrap_or(port),
            "--media" => media = args.next().map(PathBuf::from).unwrap_or(media),
            "--lan" => lan = true,
            "--idp" => idp = args.next().and_then(|p| p.parse().ok()),
            "--public-ip" => {
                lan = true;
                public = args.next().and_then(|p| p.parse().ok());
            }
            "-h" | "--help" => {
                println!("nimbus-mock-provider [--port 7878] [--lan | --public-ip 192.168.1.20] [--media sample.mp4]");
                return Ok(());
            }
            other => eprintln!("ignoring unknown argument {other}"),
        }
    }
    if !media.exists() {
        eprintln!("warning: test video not found at {}", media.display());
    }
    let (bind, public) = if lan {
        let ip = public.or_else(lan_ip);
        if ip.is_none() {
            eprintln!("could not work out this machine's LAN address; pass --public-ip <address>");
            std::process::exit(2);
        }
        (SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)), ip)
    } else {
        (SocketAddr::from(([127, 0, 0, 1], port)), None)
    };
    let addr = nimbus_test_fixtures::spawn_with_public_host(bind, public, media).await?;
    println!("\n  Nimbus mock provider on http://{addr}\n");
    println!("  Stremio add-on   http://{addr}/stremio/manifest.json");
    println!("  Custom v1 API    http://{addr}/custom/v1/manifest\n");
    if lan {
        println!("  Listening on all interfaces. Allow it through your firewall if the TV can't connect.");
    }
    println!("  It's a local address, so Nimbus will ask you to allow {addr} the first time.");
    if let Some(p) = idp {
        let host = public.map(|ip| ip.to_string()).unwrap_or_else(|| "127.0.0.1".into());
        let bind_ip: IpAddr = if lan { Ipv4Addr::UNSPECIFIED.into() } else { Ipv4Addr::LOCALHOST.into() };
        let oidc = nimbus_test_fixtures::oidc::spawn_oidc_as(SocketAddr::new(bind_ip, p), Some(format!("http://{host}:{p}"))).await?;
        let issuer = oidc.issuer.clone();
        println!("  Test identity provider (TESTS ONLY) on {issuer}");
        println!("  Run the sync server against it with:");
        println!("    OIDC_ISSUER={issuer} OIDC_ALLOW_HTTP=1 OIDC_CLIENT_ID=nimbus-app OIDC_AUDIENCE=nimbus-sync \\");
        println!("    OIDC_REQUEST_AUDIENCE=nimbus-sync DATABASE_URL=postgres://... cargo run -p nimbus-sync-server");
        println!("  Device codes are approved at {issuer}/device?user_code=CODE\n");
    }
    println!("  Press Ctrl+C to stop.");
    tokio::signal::ctrl_c().await?;
    Ok(())
}
