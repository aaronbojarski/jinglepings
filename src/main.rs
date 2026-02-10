use std::fs;
use std::path::PathBuf;
use std::str::FromStr;

use anyhow::{Context, Result, anyhow};
use bytes::Bytes;
use chrono::Utc;
use clap::Parser;
use scion_proto::{
    packet::{ByEndpoint, ScionPacketScmp},
    scmp::{ScmpEchoRequest, ScmpMessage},
};
use scion_stack::path::manager::traits::PathManager;
use scion_stack::scionstack::ScionStackBuilder;
use tracing::{debug, info};
use url::Url;

#[derive(Parser, Debug)]
#[clap(
    name = "jinglepings",
    about = "Jinglepings SCION",
    arg_required_else_help = true
)]
struct Opt {
    /// Local address to bind to
    #[clap(long = "bind")]
    bind: Option<scion_proto::address::SocketAddr>,

    /// Address of the endhost API to connect to for scion path resolution.
    #[clap(long = "endhost-api")]
    endhost_api_address: Url,

    /// Path to the Snap token file for authentication with the endhost API
    #[clap(long = "snap-token", value_name = "FILE")]
    snap_token_path: Option<PathBuf>,

    /// Tracing level (trace, debug, info, warn, error)
    #[clap(long = "log", default_value = "info")]
    log_level: tracing::Level,
}

fn main() -> Result<(), anyhow::Error> {
    let opt = Opt::parse();
    let result = run_client(opt);
    if let Err(ref err) = result {
        tracing::error!(error = %err, "command failed");
    }
    result
}

#[tokio::main]
async fn run_client(opt: Opt) -> Result<(), anyhow::Error> {
    tracing_subscriber::fmt()
        .with_max_level(opt.log_level)
        .try_init()
        .map_err(|err| anyhow!("failed to init tracing: {err}"))?;

    let mut builder = ScionStackBuilder::new(opt.endhost_api_address.clone());
    if let Some(token_path) = &opt.snap_token_path {
        let snap_token = fs::read_to_string(token_path)
            .with_context(|| format!("failed to read token file {:?}", token_path))?
            .trim()
            .to_string();
        if snap_token.is_empty() {
            anyhow::bail!("token file {:?} is empty", token_path);
        }
        builder = builder.with_auth_token(snap_token);
    }
    let client_network_stack = builder.build().await?;

    let sender = client_network_stack.bind_raw(opt.bind).await.unwrap();
    let path_manager = client_network_stack.create_path_manager();

    let isd_as = "64-2:0:9c".parse().unwrap();

    // Create an SCMP echo request towards the receiver sockets.
    let path = path_manager
        .path_wait(sender.local_addr().isd_asn(), isd_as, Utc::now())
        .await
        .unwrap();

    for x in 0..1920 {
        info!("Sending pings for x={}", x);
        for y in 0..1080 {
            let opacity = rand::random::<u8>();
            let red = rand::random::<u8>();
            let green = rand::random::<u8>();
            let blue = rand::random::<u8>();

            let addr = scion_proto::address::ScionAddr::from_str(&format!(
                "64-2:0:9c,fd00::{:x?}:{:x?}:{:x?}{:x?}:{:x?}{:x?}",
                x, y, opacity, red, green, blue,
            ));

            let echo_request = ScionPacketScmp::new(
                ByEndpoint {
                    source: sender.local_addr().scion_address(),
                    destination: addr.unwrap(),
                },
                path.data_plane_path.clone(),
                ScmpMessage::EchoRequest(ScmpEchoRequest::new(1234, 1, Bytes::from_static(b""))),
            )
            .unwrap();

            sender.send(echo_request.into()).await.unwrap();
            debug!("Sent ping to pixel ({}, {})", x, y);
        }
    }

    Ok(())
}
