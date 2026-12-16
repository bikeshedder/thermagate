use std::sync::Arc;

use axum::{
    Json, Router,
    extract::State,
    http::{StatusCode, Uri, header},
    response::{Html, IntoResponse, Sse, sse},
    routing::get,
};
use internment::Intern;
use rust_embed::Embed;
use serde::{Deserialize, Serialize};
use socketcan::EmbeddedFrame;
use socketioxide::{
    SocketIo,
    extract::{AckSender, Data, SocketRef},
};
use tokio::sync::{broadcast, watch};
use tokio_stream::{StreamExt, wrappers::BroadcastStream};
use tower_http::cors::CorsLayer;
use tracing::{info, warn};

use crate::{
    bus_scan::{BusScanner, ScanError, ScanState},
    can::{
        self,
        driver::{CanDriver, ReceivedMessage},
        message::MessageType,
    },
    catalog::{Catalog, pages::Page, param::Param as CatalogParam},
    commands::gateway::{Params, WriteError},
    config::HttpConfig,
    model::value::Value,
    utils::warn_if_err,
};

#[derive(Embed)]
#[folder = "frontend/dist"]
struct Assets;

#[derive(Clone)]
struct AppState {
    pub catalog: Arc<Catalog>,
    pub params: Params,
    pub can: Arc<CanDriver>,
    pub scanner: Arc<BusScanner>,
}

pub async fn run_server(
    config: &HttpConfig,
    catalog: Arc<Catalog>,
    params_data: Params,
    can: Arc<CanDriver>,
    scanner: Arc<BusScanner>,
) {
    let (io_svc, io) = SocketIo::new_svc();
    io.ns("/", {
        let params_data = params_data.clone();
        let catalog = catalog.clone();
        |socket: SocketRef| async move {
            info!("Socket.IO connected: {:?} {:?}", socket.ns(), socket.id);
            {
                let params = params_data.values.lock().await;
                if let Err(e) = socket.emit("params", &*params) {
                    warn!("socket.emit failed for params: {}", e);
                }
            }
            socket.on("read", {
                let params_data = params_data.clone();
                let catalog = catalog.clone();
                move |Data::<ReadRequest>(request)| async move {
                    let requested = request.params.iter().filter_map(|p| {
                        let device = p.device.parse::<can::device::Device>().ok()?;
                        Some((device, catalog.param_by_name(&p.param)?))
                    });
                    params_data.read(requested).await;
                }
            });
            socket.on(
                "write",
                move |Data::<WriteRequest>(request), ack: AckSender| async move {
                    let result = match (
                        request.device.parse::<can::device::Device>(),
                        catalog.param_by_name(&request.param),
                    ) {
                        (Ok(device), Some(param)) => {
                            params_data.write(device, param, &request.value).await
                        }
                        _ => Err(WriteError::NotWritable),
                    };
                    let reply = match result {
                        Ok(()) => WriteReply::Ok,
                        Err(e) => WriteReply::Error(e.code()),
                    };
                    let _ = ack.send(&reply);
                },
            );
        }
    });

    tokio::spawn(can_sender(catalog.clone(), can.rx(), io.clone()));
    tokio::spawn(param_sender(params_data.tx.subscribe(), io.clone()));
    tokio::spawn(bus_scan_sender(scanner.subscribe(), io.clone()));

    let app = Router::new() //
        .route("/api/v1/catalog", get(get_catalog))
        .route("/api/v1/params", get(params))
        .route("/api/v1/can_monitor", get(can_monitor))
        .route("/api/v1/bus_scan", get(get_bus_scan).post(post_bus_scan))
        .with_state(AppState {
            catalog: catalog.clone(),
            can: can.clone(),
            params: params_data,
            scanner,
        })
        .route_service("/socket.io/", io_svc)
        .layer(CorsLayer::permissive())
        .fallback(static_handler);
    tracing::debug!("listening on http://{}", config.listen);
    let listener = tokio::net::TcpListener::bind(config.listen).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}

/// Params to read on demand: those of the page the web UI shows
#[derive(Debug, Deserialize)]
struct ReadRequest {
    params: Vec<ReadParam>,
}

#[derive(Debug, Deserialize)]
struct ReadParam {
    device: String,
    param: String,
}

/// A value to write, as the param takes it as text
#[derive(Debug, Deserialize)]
struct WriteRequest {
    device: String,
    param: String,
    value: String,
}

/// The outcome of a write: `"ok"` or `{"error": "<code>"}`
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
enum WriteReply {
    Ok,
    Error(&'static str),
}

const ASSET_EXTENSIONS: &[&str] = &["css", "jpg", "js", "png", "webmanifest", "woff2"];

async fn static_handler(uri: Uri) -> impl IntoResponse {
    let path = uri.path().trim_start_matches('/');
    match path.rsplit_once(".") {
        Some((_, ext)) if ASSET_EXTENSIONS.contains(&ext) => {
            if let Some(content) = Assets::get(path) {
                let mime = mime_guess::from_path(path).first_or_octet_stream();
                ([(header::CONTENT_TYPE, mime.as_ref())], content.data).into_response()
            } else {
                (StatusCode::NOT_FOUND, "404").into_response()
            }
        }
        _ => {
            let content = Assets::get("index.html").unwrap();
            Html(content.data).into_response()
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Device {
    pub id: u16,
    pub name: String,
}

impl From<can::device::Device> for Device {
    fn from(value: can::device::Device) -> Self {
        Self {
            id: value.id(),
            name: value.key(),
        }
    }
}

#[derive(Serialize)]
pub struct CanParam {
    pub id: u16,
    pub name: Option<Intern<String>>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct ParamInfo {
    pub id: u16,
    pub name: Intern<String>,
}

impl From<&CatalogParam> for ParamInfo {
    fn from(value: &CatalogParam) -> Self {
        Self {
            id: value.id,
            name: value.name,
        }
    }
}

#[derive(Serialize)]
struct CanMessage<'a> {
    raw: &'a [u8],
    sender: Device,
    receiver: Device,
    r#type: MessageType,
    param: CanParam,
    value: Option<Value>,
}

#[derive(Debug, Serialize)]
pub struct ParamUpdate {
    pub device: Device,
    pub param: ParamInfo,
    pub value: crate::commands::gateway::Param,
}

async fn can_sender(
    catalog: Arc<Catalog>,
    mut rx: broadcast::Receiver<ReceivedMessage>,
    io: SocketIo,
) {
    while let Ok(msg) = rx.recv().await {
        let p_v = msg.decode_param(&catalog);
        warn_if_err(
            io.emit(
                "can",
                &CanMessage {
                    raw: msg.frame.data(),
                    sender: Device::from(msg.sender),
                    receiver: Device::from(msg.receiver),
                    r#type: msg.r#type,
                    param: CanParam {
                        id: msg.param,
                        name: p_v.as_ref().map(|(p, _)| p.name),
                    },
                    value: if matches!(msg.r#type, MessageType::Response | MessageType::Set) {
                        p_v.and_then(|(_, v)| v)
                    } else {
                        None
                    },
                },
            )
            .await,
            "io.emit(\"can\", ...) failed",
        );
    }
}

async fn param_sender(mut rx: broadcast::Receiver<Arc<ParamUpdate>>, io: SocketIo) {
    while let Ok(update) = rx.recv().await {
        warn_if_err(
            io.emit("param", &update).await,
            "io.emit(\"param\", ...) failed",
        );
    }
}

#[derive(Debug, Serialize)]
struct WebCatalog<'a> {
    params: &'a Vec<CatalogParam>,
    pages: Vec<Page>,
}

async fn get_catalog(state: State<AppState>) -> impl IntoResponse {
    // XXX add caching
    let config = WebCatalog {
        params: &state.catalog.params,
        pages: state.catalog.pages.clone(),
    };
    Json(config).into_response()
}

async fn params(state: State<AppState>) -> impl IntoResponse {
    let values = state.params.values.lock().await.clone();
    Json(values)
}

async fn can_monitor(state: State<AppState>) -> impl IntoResponse {
    let stream = BroadcastStream::new(state.can.rx())
        .map(|msg| msg.map(|m| sse::Event::default().json_data(*m).unwrap()));
    Sse::new(stream)
}

async fn bus_scan_sender(mut rx: watch::Receiver<ScanState>, io: SocketIo) {
    while rx.changed().await.is_ok() {
        let state = rx.borrow_and_update().clone();
        warn_if_err(
            io.emit("bus_scan", &state).await,
            "io.emit(\"bus_scan\", ...) failed",
        );
    }
}

async fn get_bus_scan(state: State<AppState>) -> impl IntoResponse {
    Json(state.scanner.state())
}

/// Scans the bus and returns the result.
async fn post_bus_scan(state: State<AppState>) -> impl IntoResponse {
    match state.scanner.scan().await {
        Ok(result) => Json(result).into_response(),
        Err(e @ ScanError::NotConnected) => {
            (StatusCode::SERVICE_UNAVAILABLE, e.to_string()).into_response()
        }
        Err(e @ ScanError::Shutdown) => {
            (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response()
        }
    }
}
