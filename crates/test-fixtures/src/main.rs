//! `nimbus-mock-provider [--port 7878] [--lan | --public-ip 192.168.1.20] [--media path/to/sample.mp4] [--idp 7879]`
//!
//! `--lan` listens on every interface and advertises this machine's LAN
//! address, so an Android TV or phone on the same network can use it.
//! `--public-ip` does the same with an address you choose (IPv4 or IPv6).
//!
//! `--idp PORT` also starts the test identity provider (for trying the sync
//! server locally; never use it for real accounts).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::path::PathBuf;

/// The address this machine uses to reach the LAN. Connecting a UDP socket
/// sends nothing; it only asks the OS which interface it would route through.
fn lan_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    s.local_addr().ok().map(|a| a.ip()).filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
}

/// The next command-line value, parsed; a missing or malformed one stops the program instead of being ignored.
fn next_arg<T: std::str::FromStr>(args: &mut impl Iterator<Item = String>, flag: &str) -> T {
    let Some(val) = args.next() else {
        eprintln!("missing value for {flag}");
        std::process::exit(2);
    };
    match val.parse::<T>() {
        Ok(parsed) => parsed,
        Err(_) => {
            eprintln!("invalid value {val:?} for {flag}");
            std::process::exit(2);
        }
    }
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
            "--port" => port = next_arg(&mut args, "--port"),
            "--media" => media = PathBuf::from(next_arg::<String>(&mut args, "--media")),
            "--lan" => lan = true,
            "--idp" => idp = Some(next_arg(&mut args, "--idp")),
            "--public-ip" => {
                lan = true;
                public = Some(next_arg(&mut args, "--public-ip"));
            }
            "-h" | "--help" => {
                println!("nimbus-mock-provider [--port 7878] [--lan | --public-ip 192.168.1.20] [--media sample.mp4] [--idp 7879]");
                return Ok(());
            }
            other => eprintln!("ignoring unknown argument {other}"),
        }
    }
    if !media.exists() {
        eprintln!("warning: test video not found at {}", media.display());
    }
    let (bind, public) = if lan {
        let Some(ip) = public.or_else(lan_ip) else {
            eprintln!("could not work out this machine's LAN address; pass --public-ip <address>");
            std::process::exit(2);
        };
        // Listen on the same address family the address it advertises belongs to.
        let any: IpAddr = if ip.is_ipv6() { Ipv6Addr::UNSPECIFIED.into() } else { Ipv4Addr::UNSPECIFIED.into() };
        (SocketAddr::new(any, port), Some(ip))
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
        let public_ip = public.unwrap_or_else(|| Ipv4Addr::LOCALHOST.into());
        let bind_ip: IpAddr = match (lan, public_ip.is_ipv6()) {
            (false, _) => Ipv4Addr::LOCALHOST.into(),
            (true, true) => Ipv6Addr::UNSPECIFIED.into(),
            (true, false) => Ipv4Addr::UNSPECIFIED.into(),
        };
        // `SocketAddr` writes an IPv6 address in brackets, which a URL needs.
        let issuer_addr = SocketAddr::new(public_ip, p);
        let oidc = nimbus_test_fixtures::oidc::spawn_oidc_as(SocketAddr::new(bind_ip, p), Some(format!("http://{issuer_addr}"))).await?;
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
