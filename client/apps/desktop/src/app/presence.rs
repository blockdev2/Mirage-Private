//! Independent, read-only presence monitors for saved servers.

use super::App;
use crate::protocol::{ChannelInfo, ClientInfo, ServerInfo, Snapshot};
use reqwest::Url;
use serde::Deserialize;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;
use ts6_core::{ClientConfig, Session};

const QUERY_INTERVAL: Duration = Duration::from_secs(15);
const MAX_QUERY_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone)]
pub(super) enum Presence {
    Starting,
    Live(Arc<Snapshot>),
    Unavailable,
}

pub(super) struct Monitor {
    pub(super) query: bool,
    state: Arc<Mutex<Presence>>,
    // Dropping the sender cancels this worker, including an in-flight request.
    _stop: oneshot::Sender<()>,
}

impl Monitor {
    pub(super) fn state(&self) -> Presence {
        self.state.lock().expect("presence lock poisoned").clone()
    }
}

pub(super) struct Setup {
    pub(super) address: String,
    pub(super) name: String,
    query: bool,
    endpoint: String,
    secret: String,
    error: Option<&'static str>,
}

impl Setup {
    pub(super) fn new(address: String, name: String) -> Self {
        Self {
            address,
            name,
            query: true,
            endpoint: String::new(),
            secret: String::new(),
            error: None,
        }
    }
}

enum Source {
    Query {
        endpoint: Url,
        key: Option<reqwest::header::HeaderValue>,
        name: String,
    },
    TeamSpeak(ClientConfig),
}

impl Source {
    fn start(self, ctx: egui::Context) -> std::io::Result<Monitor> {
        let query = matches!(&self, Self::Query { .. });
        let state = Arc::new(Mutex::new(Presence::Starting));
        let worker_state = Arc::clone(&state);
        let (stop, stopped) = oneshot::channel();
        std::thread::Builder::new()
            .name("mirage-presence".into())
            .spawn(move || {
                let publish = |status| {
                    *worker_state.lock().expect("presence lock poisoned") = status;
                    ctx.request_repaint();
                };
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                if let Ok(runtime) = runtime {
                    runtime.block_on(async {
                        match self {
                            Self::Query {
                                endpoint,
                                key,
                                name,
                            } => {
                                tokio::select! {
                                    biased;
                                    _ = stopped => {}
                                    _ = query_loop(endpoint, key, name, &publish) => {}
                                }
                            }
                            Self::TeamSpeak(config) => {
                                voice_monitor(config, stopped, &publish).await
                            }
                        }
                    });
                }
                publish(Presence::Unavailable);
            })?;
        Ok(Monitor {
            query,
            state,
            _stop: stop,
        })
    }
}

async fn voice_monitor(
    config: ClientConfig,
    mut stopped: oneshot::Receiver<()>,
    publish: &impl Fn(Presence),
) {
    let connected = tokio::select! {
        biased;
        _ = &mut stopped => return,
        result = Session::connect(config) => result,
    };
    let Ok(mut session) = connected else { return };
    let mut dirty = true;
    loop {
        if dirty {
            let Some(snapshot) = voice_snapshot(&session) else {
                break;
            };
            publish(Presence::Live(Arc::new(snapshot)));
        }
        dirty = tokio::select! {
            biased;
            _ = &mut stopped => break,
            item = session.next_item() => match item {
                Some(ts6_core::session::Item::StateChanged) => true,
                Some(ts6_core::session::Item::Reconnecting) | None => break,
                _ => false,
            }
        };
    }
    let _ = session.disconnect().await;
}

fn voice_snapshot(session: &Session) -> Option<Snapshot> {
    let value = serde_json::to_value(session.snapshot().ok()?).ok()?;
    let mut snapshot = serde_json::from_value::<Snapshot>(value).ok()?;
    snapshot.clients.retain(|client| !client.is_self);
    count_clients(&mut snapshot.channels, &snapshot.clients);
    Some(snapshot)
}

fn query_endpoint(input: &str) -> Option<Url> {
    let mut url = Url::parse(input.trim()).ok()?;
    let loopback = url
        .host_str()?
        .trim_matches(['[', ']'])
        .parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback());
    if !(url.scheme() == "https" || (url.scheme() == "http" && loopback))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let server = url.path().trim_matches('/').parse::<u32>().ok()?;
    if server == 0 {
        return None;
    }
    url.set_path(&format!("/{server}/"));
    Some(url)
}

/// Why a query gave nothing.
#[derive(Debug, PartialEq, Eq)]
enum QueryFailure {
    /// The network or the server had a problem that may pass.
    Passing,
    /// A refusal or an answer that makes no sense: asking again will not help.
    Final,
}

async fn query_loop(
    endpoint: Url,
    key: Option<reqwest::header::HeaderValue>,
    name: String,
    publish: &impl Fn(Presence),
) {
    let Ok(client) = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
    else {
        return;
    };
    let mut interval = tokio::time::interval(QUERY_INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        match query_snapshot(&client, &endpoint, key.as_ref(), &name).await {
            Ok(snapshot) => publish(Presence::Live(Arc::new(snapshot))),
            Err(QueryFailure::Passing) => publish(Presence::Unavailable),
            // Do not keep retrying invalid credentials or permissions.
            Err(QueryFailure::Final) => return,
        }
    }
}

async fn query_snapshot(
    client: &reqwest::Client,
    endpoint: &Url,
    key: Option<&reqwest::header::HeaderValue>,
    name: &str,
) -> Result<Snapshot, QueryFailure> {
    let channels = query_list(client, endpoint, "channellist", key).await?;
    let clients = query_list(client, endpoint, "clientlist", key).await?;
    project_query_snapshot(name, channels, clients).ok_or(QueryFailure::Final)
}

#[derive(Deserialize)]
struct QueryReply {
    status: QueryStatus,
    #[serde(default)]
    body: Option<Vec<serde_json::Value>>,
}

#[derive(Deserialize)]
struct QueryStatus {
    code: u64,
}

async fn query_list(
    client: &reqwest::Client,
    endpoint: &Url,
    command: &str,
    key: Option<&reqwest::header::HeaderValue>,
) -> Result<Vec<serde_json::Value>, QueryFailure> {
    use QueryFailure::{Final, Passing};
    let mut request = client.get(endpoint.join(command).map_err(|_| Final)?);
    if let Some(key) = key {
        request = request.header("x-api-key", key);
    }
    let mut reply = request.send().await.map_err(|_| Passing)?;
    let status = reply.status();
    if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(Passing);
    }
    if !status.is_success() {
        return Err(Final);
    }
    let mut body = Vec::new();
    while let Some(part) = reply.chunk().await.map_err(|_| Passing)? {
        if part.len() > MAX_QUERY_BYTES - body.len() {
            return Err(Final);
        }
        body.extend_from_slice(&part);
    }
    let reply: QueryReply = serde_json::from_slice(&body).map_err(|_| Final)?;
    if reply.status.code != 0 {
        return Err(Final);
    }
    Ok(reply.body.unwrap_or_default())
}

fn numeric(value: &serde_json::Value, field: &str) -> Option<u64> {
    let value = value.get(field)?;
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

fn project_query_snapshot(
    name: &str,
    channels: Vec<serde_json::Value>,
    clients: Vec<serde_json::Value>,
) -> Option<Snapshot> {
    let mut channels = channels
        .iter()
        .map(|row| {
            Some(ChannelInfo {
                id: numeric(row, "cid")?,
                parent: numeric(row, "pid")?,
                name: row.get("channel_name")?.as_str()?.into(),
                has_password: numeric(row, "channel_flag_password") == Some(1),
                ..Default::default()
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let mut users = Vec::new();
    for row in &clients {
        // Query clients are not people connected to a voice channel.
        if numeric(row, "client_type")? != 0 {
            continue;
        }
        users.push(ClientInfo {
            id: u16::try_from(numeric(row, "clid")?).ok()?,
            channel_id: numeric(row, "cid")?,
            name: row.get("client_nickname")?.as_str()?.into(),
            input_muted: numeric(row, "client_input_muted") == Some(1),
            output_muted: numeric(row, "client_output_muted") == Some(1),
            ..Default::default()
        });
    }
    count_clients(&mut channels, &users);
    Some(Snapshot {
        server: ServerInfo {
            name: name.into(),
            ..Default::default()
        },
        channels,
        clients: users,
        ..Default::default()
    })
}

fn count_clients(channels: &mut [ChannelInfo], clients: &[ClientInfo]) {
    let mut counts = std::collections::HashMap::new();
    for client in clients {
        *counts.entry(client.channel_id).or_default() += 1;
    }
    for channel in channels {
        channel.clients = counts.get(&channel.id).copied().unwrap_or(0);
    }
}

impl App {
    pub(super) fn presence_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut setup) = self.presence_setup.take() else {
            return;
        };
        let mut open = true;
        let mut start = false;
        egui::Window::new("Acompanhar servidor")
            .id(egui::Id::unique("server-presence"))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.heading(&setup.name);
                let previous_mode = setup.query;
                ui.radio_value(&mut setup.query, true, "WebQuery (sem entrar no servidor)");
                ui.radio_value(
                    &mut setup.query,
                    false,
                    "Conexão sem áudio (você aparece online)",
                );
                if setup.query != previous_mode {
                    setup.secret.clear();
                    setup.error = None;
                }
                if setup.query {
                    ui.label("URL WebQuery com o ID do servidor virtual");
                    ui.add(
                        egui::TextEdit::singleline(&mut setup.endpoint)
                            .hint_text("https://servidor.example:10443/1/"),
                    );
                }
                ui.label(if setup.query {
                    "Chave de API (opcional)"
                } else {
                    "Senha do servidor (se exigida)"
                });
                ui.add(egui::TextEdit::singleline(&mut setup.secret).password(true));
                if let Some(error) = setup.error {
                    ui.label(egui::RichText::new(error).color(crate::theme::DANGER));
                }
                start = ui.button("Iniciar acompanhamento").clicked();
            });
        if start {
            match self.start_presence(&setup, ctx) {
                Ok(()) => return,
                Err(error) => setup.error = Some(error),
            }
        }
        if open {
            self.presence_setup = Some(setup);
        }
    }

    fn start_presence(&mut self, setup: &Setup, ctx: &egui::Context) -> Result<(), &'static str> {
        let address = crate::store::normalize_address(&setup.address);
        self.presence
            .retain(|address, _| self.store.saved_server(address).is_some());
        if self.store.saved_server(&address).is_none() {
            return Err("Este servidor não está mais na lista de servidores salvos.");
        }
        let source = if setup.query {
            let endpoint = query_endpoint(&setup.endpoint).ok_or(
                "Informe uma URL HTTPS com o ID do servidor virtual. HTTP só é aceito em loopback.",
            )?;
            let key = if setup.secret.is_empty() {
                None
            } else {
                let mut key = reqwest::header::HeaderValue::from_str(&setup.secret)
                    .map_err(|_| "A chave da API tem caracteres inválidos.")?;
                key.set_sensitive(true);
                Some(key)
            };
            Source::Query {
                endpoint,
                key,
                name: setup.name.clone(),
            }
        } else {
            if self
                .session_address
                .as_deref()
                .is_some_and(|current| crate::store::normalize_address(current) == address)
                || self.pending.as_ref().is_some_and(|pending| {
                    crate::store::normalize_address(&pending.address) == address
                })
            {
                return Err("Você já está entrando neste servidor ou conectado a ele.");
            }
            let nickname = self
                .effective_nickname()
                .ok_or("Selecione um perfil com um apelido válido.")?;
            let mut config = ClientConfig::new(&setup.address, nickname);
            if !setup.secret.is_empty() {
                config.server_password = Some(setup.secret.clone());
            }
            Source::TeamSpeak(config)
        };
        let monitor = source
            .start(ctx.clone())
            .map_err(|_| "Não foi possível iniciar o acompanhamento.")?;
        self.presence.insert(address, monitor);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn webquery_reads_the_explicit_server_over_http() {
        use std::io::{BufRead, BufReader, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint =
            query_endpoint(&format!("http://{}/9/", listener.local_addr().unwrap())).unwrap();
        let fixture = std::thread::spawn(move || {
            for (command, rows) in [
                (
                    "channellist",
                    json!([{"cid":"5", "pid":"0", "channel_name":"Voice"}]),
                ),
                (
                    "clientlist",
                    json!([{"cid":"5","clid":"2","client_nickname":"Example","client_type":"0"}]),
                ),
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut read = BufReader::new(&socket);
                let mut line = String::new();
                read.read_line(&mut line).unwrap();
                assert_eq!(line.trim_end(), format!("GET /9/{command} HTTP/1.1"));
                let mut got_key = false;
                loop {
                    line.clear();
                    assert_ne!(read.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    got_key |= line.trim_end() == "x-api-key: fixture-key";
                }
                assert!(got_key);
                let body = json!({"status":{"code":0,"message":"ok"},"body":rows}).to_string();
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        let key = reqwest::header::HeaderValue::from_static("fixture-key");
        let snapshot = query_snapshot(&client, &endpoint, Some(&key), "Saved server")
            .await
            .unwrap();
        fixture.join().unwrap();
        assert_eq!(snapshot.channels[0].id, 5);
        assert_eq!(snapshot.channels[0].clients, 1);
        assert_eq!(snapshot.clients[0].channel_id, 5);
    }

    #[tokio::test]
    async fn only_a_refusal_ends_the_monitoring() {
        use std::io::{Read, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let endpoint = query_endpoint(&format!("http://{address}/1/")).unwrap();
        let server = std::thread::spawn(move || {
            for status in ["503 Busy", "401 Unauthorized"] {
                let (mut socket, _) = listener.accept().unwrap();
                let _ = socket.read(&mut [0; 2048]);
                write!(
                    socket,
                    "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            }
        });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        for expected in [
            QueryFailure::Passing,
            QueryFailure::Final,
            // Nobody listens any more.
            QueryFailure::Passing,
        ] {
            let result = query_list(&client, &endpoint, "channellist", None).await;
            assert_eq!(result.unwrap_err(), expected);
        }
        server.join().unwrap();
    }

    #[test]
    fn query_rows_place_voice_clients_and_exclude_query_clients() {
        let snapshot = project_query_snapshot(
            "Example",
            vec![json!({"cid":"1", "pid":0, "channel_name":"General"})],
            vec![
                json!({"clid":"2","cid":1,"client_nickname":"Guest","client_type":"0"}),
                json!({"client_type":1}),
            ],
        )
        .unwrap();
        assert_eq!(snapshot.channels[0].clients, 1);
        assert_eq!(snapshot.clients[0].name, "Guest");
        assert_eq!(snapshot.clients[0].channel_id, 1);
    }

    #[test]
    fn query_endpoint_requires_an_explicit_server_id_and_protects_credentials() {
        assert_eq!(
            query_endpoint("https://example.com:10443/2")
                .unwrap()
                .path(),
            "/2/"
        );
        assert!(query_endpoint("http://127.0.0.1:10080/1/").is_some());
        assert!(query_endpoint("http://example.com:10080/1/").is_none());
        assert!(query_endpoint("https://example.com:10443/").is_none());
        assert!(query_endpoint("https://user:secret@example.com/1/").is_none());
    }
}
