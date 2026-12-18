use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Query, State},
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
    catalog::{Catalog, pages::Pages, param::Param as CatalogParam},
    commands::gateway::{Params, WriteError},
    config::HttpConfig,
    history::{
        History, HistoryError, Source,
        derived::{COPS, COPS_EXT, DERIVED, EXT},
        unix_now,
    },
    model::{string::MultilingualString, unit::Unit, value::Value},
    utils::warn_if_err,
};

#[derive(Embed)]
#[folder = "frontend/dist"]
struct Assets;

/// The external sensors as the UI knows them
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SensorsInfo {
    pub sensors: Vec<SensorInfo>,
    /// `[[heat_meter]]`: the external feed/return pair
    pub heat_meter: Option<HeatMeterInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SensorInfo {
    pub id: String,
    pub name: Option<String>,
    /// K, from the config
    pub offset: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct HeatMeterInfo {
    pub id: String,
    pub name: Option<String>,
    pub feed: String,
    #[serde(rename = "return")]
    pub return_: String,
}

impl SensorsInfo {
    pub fn new(
        sensors: &[crate::sensor::SensorConfig],
        heat_meter: Option<&crate::sensor::HeatMeterConfig>,
    ) -> Self {
        Self {
            sensors: sensors
                .iter()
                .map(|s| SensorInfo {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    offset: s.offset,
                })
                .collect(),
            heat_meter: heat_meter.map(|h| HeatMeterInfo {
                id: h.id.clone(),
                name: h.name.clone(),
                feed: h.feed.clone(),
                return_: h.return_.clone(),
            }),
        }
    }
}

#[derive(Clone)]
struct AppState {
    pub catalog: Arc<Catalog>,
    pub sensors: Arc<SensorsInfo>,
    pub params: Params,
    pub can: Arc<CanDriver>,
    pub scanner: Arc<BusScanner>,
    pub history: Option<History>,
}

pub async fn run_server(
    config: &HttpConfig,
    catalog: Arc<Catalog>,
    params_data: Params,
    can: Arc<CanDriver>,
    scanner: Arc<BusScanner>,
    history: Option<History>,
    sensors: SensorsInfo,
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
                            params_data
                                .write(device, param, &request.value, Source::Web)
                                .await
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
        .route("/api/v1/history/series", get(history_series))
        .route("/api/v1/history/states", get(history_states))
        .route("/api/v1/history/summary", get(history_summary))
        .route("/api/v1/history/daily", get(history_daily))
        .route("/api/v1/history/cycles", get(history_cycles))
        .route("/api/v1/history/standby", get(history_standby))
        .route("/api/v1/history/months", get(history_months))
        .route("/api/v1/settings_log", get(settings_log))
        .with_state(AppState {
            catalog: catalog.clone(),
            sensors: Arc::new(sensors),
            can: can.clone(),
            params: params_data,
            scanner,
            history,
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
#[serde(rename_all = "camelCase")]
struct WebCatalog<'a> {
    params: &'a Vec<CatalogParam>,
    /// The external sensors and the pair
    #[serde(flatten)]
    sensors: &'a SensorsInfo,
    pages: Pages,
    /// The values worked out from several params (device `derived`)
    derived: Vec<DerivedInfo>,
}

#[derive(Debug, Serialize)]
struct DerivedInfo {
    name: &'static str,
    label: MultilingualString,
    unit: Option<Unit>,
    scale: u32,
}

async fn get_catalog(state: State<AppState>) -> impl IntoResponse {
    // XXX add caching
    let config = WebCatalog {
        params: &state.catalog.params,
        sensors: &state.sensors,
        pages: state.catalog.pages.clone(),
        derived: DERIVED
            .iter()
            .chain(COPS)
            .chain(EXT)
            .chain(COPS_EXT)
            .map(|d| DerivedInfo {
                name: d.name,
                label: MultilingualString {
                    en: Intern::from_ref(d.label.0),
                    de: Intern::from_ref(d.label.1),
                },
                unit: d.unit,
                scale: d.scale,
            })
            .collect(),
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

/// A time range in unix seconds; default: the last 24 hours
#[derive(Debug, Deserialize)]
struct Range {
    from: Option<i64>,
    to: Option<i64>,
}

impl Range {
    fn get(&self) -> (i64, i64) {
        range(self.from, self.to)
    }
}

/// `from` and `to` in unix seconds; default: the last 24 hours
fn range(from: Option<i64>, to: Option<i64>) -> (i64, i64) {
    let to = to.unwrap_or_else(unix_now);
    (from.unwrap_or(to - 86400), to)
}

// `from` and `to` aren't a flattened `Range` in the queries below: serde's
// flatten turns the numbers of a query string into strings.

#[derive(Debug, Deserialize)]
struct SeriesQuery {
    device: String,
    /// Comma-separated
    param: String,
    /// Bucket length: 60, 300 or 3600; default: picked by the range
    step: Option<i64>,
    from: Option<i64>,
    to: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct StatesQuery {
    device: String,
    param: String,
    from: Option<i64>,
    to: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct SettingsLogQuery {
    device: Option<String>,
    param: Option<String>,
    /// Default: 1000
    limit: Option<u32>,
    from: Option<i64>,
    to: Option<i64>,
}

/// The reply of the history's routes while it is disabled
fn history_disabled() -> axum::response::Response {
    (StatusCode::NOT_FOUND, "The history is disabled").into_response()
}

/// The result of a history query as JSON
fn history_reply<T: Serialize>(result: Result<T, HistoryError>) -> axum::response::Response {
    match result {
        Ok(value) => Json(value).into_response(),
        Err(e) => {
            warn!("History query failed: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response()
        }
    }
}

/// `?device=hg1&param=outside_temp,return_flow_temp&from=…&to=…` (device
/// `derived` for `delta_t`, `heat_power`, …)
async fn history_series(state: State<AppState>, query: Query<SeriesQuery>) -> impl IntoResponse {
    let Some(history) = &state.history else {
        return history_disabled();
    };
    let (from, to) = range(query.from, query.to);
    let params = query
        .param
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect();
    history_reply(
        history
            .series(query.device.clone(), params, from, to, query.step)
            .await,
    )
}

/// `?device=hg1&param=mode&from=…&to=…`
async fn history_states(state: State<AppState>, query: Query<StatesQuery>) -> impl IntoResponse {
    let Some(history) = &state.history else {
        return history_disabled();
    };
    let (from, to) = range(query.from, query.to);
    match history
        .states(query.device.clone(), query.param.clone(), from, to)
        .await
    {
        Ok(None) => (StatusCode::NOT_FOUND, "Unknown param").into_response(),
        result => history_reply(result),
    }
}

async fn history_summary(state: State<AppState>, query: Query<Range>) -> impl IntoResponse {
    let Some(history) = &state.history else {
        return history_disabled();
    };
    let (from, to) = query.get();
    history_reply(history.summary(from, to).await)
}

async fn history_daily(state: State<AppState>, query: Query<Range>) -> impl IntoResponse {
    let Some(history) = &state.history else {
        return history_disabled();
    };
    let (from, to) = query.get();
    history_reply(history.daily(from, to).await)
}

/// `?from=…&to=…`: the compressor's cycles that started then
async fn history_cycles(state: State<AppState>, query: Query<Range>) -> impl IntoResponse {
    let Some(history) = &state.history else {
        return history_disabled();
    };
    let (from, to) = query.get();
    history_reply(history.cycles(from, to).await)
}

/// `?from=…&to=…`: the standby periods, for the sensors' offsets
async fn history_standby(state: State<AppState>, query: Query<Range>) -> impl IntoResponse {
    let Some(history) = &state.history else {
        return history_disabled();
    };
    let (from, to) = query.get();
    history_reply(history.standby(from, to).await)
}

async fn history_months(state: State<AppState>) -> impl IntoResponse {
    let Some(history) = &state.history else {
        return history_disabled();
    };
    history_reply(history.months().await)
}

/// `?from=…&to=…&device=hc1&param=max_feed_temp&limit=100`, newest first
async fn settings_log(state: State<AppState>, query: Query<SettingsLogQuery>) -> impl IntoResponse {
    let Some(history) = &state.history else {
        return history_disabled();
    };
    let (from, to) = range(query.from, query.to);
    history_reply(
        history
            .settings_log(
                from,
                to,
                query.device.clone(),
                query.param.clone(),
                query.limit.unwrap_or(1000),
            )
            .await,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query<T: serde::de::DeserializeOwned>(uri: &str) -> T {
        Query::<T>::try_from_uri(&uri.parse().unwrap()).unwrap().0
    }

    #[test]
    fn history_queries() {
        let q: SeriesQuery = query("/?device=hg1&param=a,b&from=1797446995&step=60");
        assert_eq!((q.from, q.to, q.step), (Some(1797446995), None, Some(60)));
        let q: StatesQuery = query("/?device=hg1&param=mode&from=1&to=2");
        assert_eq!(range(q.from, q.to), (1, 2));
        let q: SettingsLogQuery = query("/?limit=5&to=100");
        assert_eq!(
            (q.limit, range(q.from, q.to)),
            (Some(5), (100 - 86400, 100))
        );
        let q: Range = query("/?from=7");
        assert_eq!(q.from, Some(7));
    }
}
