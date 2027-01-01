//! End-to-end tests for `syncplay-server` over real TCP sockets.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, RootCertStore};
use syncplay_core::network::messages::ProtocolMessage;
use syncplay_core::network::protocol::SyncplayCodec;
use syncplay_server::{start_server, ServerConfig};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_util::codec::Framed;

fn local_config() -> ServerConfig {
    ServerConfig {
        port: 0,
        listen_ipv4: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        listen_ipv6: None,
        ..ServerConfig::default()
    }
}

async fn connect(port: u16) -> Framed<TcpStream, SyncplayCodec> {
    let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    Framed::new(stream, SyncplayCodec::new())
}

async fn send_raw(stream: &mut Framed<TcpStream, SyncplayCodec>, line: &str) {
    use tokio::io::AsyncWriteExt;
    stream
        .get_mut()
        .write_all(format!("{line}\r\n").as_bytes())
        .await
        .unwrap();
}

async fn recv(framed: &mut Framed<TcpStream, SyncplayCodec>) -> Option<ProtocolMessage> {
    timeout(Duration::from_secs(2), framed.next())
        .await
        .ok()
        .flatten()
        .and_then(Result::ok)
}

async fn recv_until<F>(
    framed: &mut Framed<TcpStream, SyncplayCodec>,
    mut pred: F,
) -> ProtocolMessage
where
    F: FnMut(&ProtocolMessage) -> bool,
{
    timeout(Duration::from_secs(3), async {
        loop {
            match framed.next().await {
                Some(Ok(msg)) if pred(&msg) => return msg,
                Some(Ok(_)) => continue,
                other => panic!("connection closed before expected message: {other:?}"),
            }
        }
    })
    .await
    .expect("timed out waiting for expected message")
}

#[tokio::test]
async fn hello_list_set_state_and_chat_roundtrip() {
    let server = start_server(local_config()).await.unwrap();
    let mut alice = connect(server.port()).await;
    send_raw(
        &mut alice,
        r#"{"Hello":{"username":"alice","room":{"name":"room"},"version":"1.7.5","realversion":"1.7.5"}}"#,
    )
    .await;
    let hello = recv_until(&mut alice, |m| matches!(m, ProtocolMessage::Hello { .. })).await;
    let ProtocolMessage::Hello { Hello } = hello else {
        unreachable!()
    };
    assert_eq!(Hello.username, "alice");
    assert_eq!(Hello.realversion, "1.7.6");
    assert_eq!(Hello.room.unwrap().name, "room");

    // First periodic State arrives within ~1s.
    let state = recv_until(&mut alice, |m| matches!(m, ProtocolMessage::State { .. })).await;
    let ProtocolMessage::State { State } = state else {
        unreachable!()
    };
    assert!(State.playstate.unwrap().paused);

    // Chat echoes back to the sender.
    send_raw(&mut alice, r#"{"Chat":"hello world"}"#).await;
    let chat = recv_until(&mut alice, |m| matches!(m, ProtocolMessage::Chat { .. })).await;
    let ProtocolMessage::Chat { Chat } = chat else {
        unreachable!()
    };
    let syncplay_core::network::messages::ChatMessage::Entry { username, message } = Chat else {
        panic!("expected chat entry");
    };
    assert_eq!(username, "alice");
    assert_eq!(message, "hello world");

    // List includes alice.
    send_raw(&mut alice, r#"{"List":null}"#).await;
    let list = recv_until(&mut alice, |m| matches!(m, ProtocolMessage::List { .. })).await;
    let ProtocolMessage::List { List: Some(list) } = list else {
        unreachable!()
    };
    assert!(list["room"].contains_key("alice"));

    server.shutdown().await;
}

#[tokio::test]
async fn unauthenticated_command_and_bad_json_are_dropped_with_error() {
    let server = start_server(local_config()).await.unwrap();

    let mut early = connect(server.port()).await;
    send_raw(&mut early, r#"{"List":null}"#).await;
    let msg = recv(&mut early).await.expect("expected Error");
    assert!(matches!(
        msg,
        ProtocolMessage::Error { Error } if Error.message.contains("known to server")
    ));
    assert!(
        recv(&mut early).await.is_none(),
        "server must close after Error"
    );

    let mut garbage = connect(server.port()).await;
    send_raw(&mut garbage, "this is not json").await;
    let msg = recv(&mut garbage).await.expect("expected Error");
    assert!(matches!(msg, ProtocolMessage::Error { .. }));
    assert!(recv(&mut garbage).await.is_none());

    server.shutdown().await;
}

#[tokio::test]
async fn persistent_rooms_survive_server_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("rooms.db");

    let config = ServerConfig {
        rooms_db_file: Some(db_path.clone()),
        ..local_config()
    };
    let server = start_server(config.clone()).await.unwrap();
    let mut alice = connect(server.port()).await;
    send_raw(
        &mut alice,
        r#"{"Hello":{"username":"alice","room":{"name":"saved"},"version":"1.7.5","realversion":"1.7.5"}}"#,
    )
    .await;
    recv_until(&mut alice, |m| matches!(m, ProtocolMessage::Hello { .. })).await;
    send_raw(
        &mut alice,
        r#"{"Set":{"playlistChange":{"files":["ep1.mkv","ep2.mkv"]}}}"#,
    )
    .await;
    send_raw(&mut alice, r#"{"Set":{"playlistIndex":{"index":1}}}"#).await;
    // Give the actor a moment to flush DB writes before shutting down.
    tokio::time::sleep(Duration::from_millis(200)).await;
    server.shutdown().await;
    drop(alice);

    let restarted = start_server(config).await.unwrap();
    let mut bob = connect(restarted.port()).await;
    send_raw(
        &mut bob,
        r#"{"Hello":{"username":"bob","room":{"name":"saved"},"version":"1.7.5","realversion":"1.7.5"}}"#,
    )
    .await;
    let playlist = recv_until(
        &mut bob,
        |m| matches!(m, ProtocolMessage::Set { Set } if Set.playlist_change.is_some()),
    )
    .await;
    let ProtocolMessage::Set { Set } = playlist else {
        unreachable!()
    };
    assert_eq!(
        Set.playlist_change.unwrap().files,
        vec!["ep1.mkv".to_string(), "ep2.mkv".to_string()]
    );
    let index = recv_until(
        &mut bob,
        |m| matches!(m, ProtocolMessage::Set { Set } if Set.playlist_index.is_some()),
    )
    .await;
    let ProtocolMessage::Set { Set } = index else {
        unreachable!()
    };
    assert_eq!(Set.playlist_index.unwrap().index, Some(1));

    restarted.shutdown().await;
}

#[tokio::test]
async fn start_tls_upgrades_connection_and_accepts_hello() {
    let dir = tempfile::tempdir().unwrap();
    let certified = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    std::fs::write(dir.path().join("cert.pem"), certified.cert.pem()).unwrap();
    std::fs::write(
        dir.path().join("privkey.pem"),
        certified.signing_key.serialize_pem(),
    )
    .unwrap();
    let root: CertificateDer<'static> = certified.cert.der().clone();

    let server = start_server(ServerConfig {
        tls_dir: Some(dir.path().to_path_buf()),
        ..local_config()
    })
    .await
    .unwrap();

    let mut plain = connect(server.port()).await;
    send_raw(&mut plain, r#"{"TLS":{"startTLS":"send"}}"#).await;
    let response = recv(&mut plain).await.expect("TLS response");
    assert!(matches!(
        response,
        ProtocolMessage::TLS { TLS } if TLS.start_tls.as_deref() == Some("true")
    ));

    let mut roots = RootCertStore::empty();
    roots.add(root).unwrap();
    #[allow(deprecated, reason = "matches server TLS backend")]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let client_config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let connector = TlsConnector::from(Arc::new(client_config));
    let tcp = plain.into_inner();
    let tls_stream = connector
        .connect(ServerName::try_from("localhost").unwrap(), tcp)
        .await
        .unwrap();
    let mut tls = Framed::new(tls_stream, SyncplayCodec::new());

    tls.send(ProtocolMessage::Hello {
        Hello: syncplay_core::network::messages::HelloMessage {
            username: "secure".to_string(),
            password: None,
            room: Some(syncplay_core::network::messages::RoomInfo {
                name: "room".to_string(),
                password: None,
            }),
            version: "1.7.5".to_string(),
            realversion: "1.7.5".to_string(),
            features: None,
            motd: None,
        },
    })
    .await
    .unwrap();

    let hello = timeout(Duration::from_secs(2), async {
        loop {
            match tls.next().await {
                Some(Ok(msg @ ProtocolMessage::Hello { .. })) => return msg,
                Some(Ok(_)) => continue,
                other => panic!("TLS connection closed before Hello: {other:?}"),
            }
        }
    })
    .await
    .unwrap();
    let ProtocolMessage::Hello { Hello } = hello else {
        unreachable!()
    };
    assert_eq!(Hello.username, "secure");

    server.shutdown().await;
}
