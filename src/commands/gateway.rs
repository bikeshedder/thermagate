use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, HashSet, hash_map::Entry},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use heinzel_sdk::Commands;
use internment::Intern;
use rust_decimal::Decimal;
use serde::{Serialize, ser::SerializeMap};
use tokio::{
    sync::{Mutex, broadcast, mpsc, oneshot},
    time::{Instant, sleep, sleep_until},
};
use tracing::{debug, info, warn};

use crate::{
    bus_scan::BusScanner,
    can::{
        device::Device,
        driver::{CanDriver, GetError, ReceivedMessage},
        message::{Message, MessageType},
        param::{CanParam, EncodeError},
    },
    catalog::{Catalog, param::Param as CatalogParam},
    commands::migrate_hass,
    config::{Config, QueryConfig},
    history::{
        self, Recorder, Source,
        derived::{self, Derived},
    },
    meter::{self, Meters},
    model::value::Value,
    mqtt::{self, Publisher},
    selection::{self, Tier},
    sensor::{self, HeatMeterConfig, Sensors},
    web::{self, ParamInfo, ParamUpdate, SensorsInfo, run_server},
};

#[derive(Debug, Clone)]
pub enum Param {
    Loading,
    /// Asked for, but the device didn't answer
    NoAnswer,
    /// The value, when it came in and its two data bytes as the bus carried them
    Value(Option<Value>, SystemTime, [u8; 2]),
}

/// `"Loading"`, `"NoAnswer"` or `{"Value": …, "at": <ms since 1970>, "raw": [hi, lo]}`
impl Serialize for Param {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Param::Loading => serializer.serialize_str("Loading"),
            Param::NoAnswer => serializer.serialize_str("NoAnswer"),
            Param::Value(value, at, raw) => {
                let at = at
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64);
                let mut map = serializer.serialize_map(Some(3))?;
                map.serialize_entry("Value", value)?;
                map.serialize_entry("at", &at)?;
                map.serialize_entry("raw", raw)?;
                map.end()
            }
        }
    }
}

/// How long a request seen on the bus may wait for its response
const ANSWER_TIMEOUT: Duration = Duration::from_secs(1);

type Values = HashMap<String, HashMap<Intern<String>, Param>>;

/// A param of a device, to read once
type Read = (Device, u16);

#[derive(Default)]
struct Reads {
    /// When each param's value came last
    last: HashMap<Read, Instant>,
    /// Reads asked for and not done yet
    pending: HashSet<Read>,
}

/// Why a write failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WriteError {
    #[error("the param can't be written")]
    NotWritable,
    #[error(transparent)]
    Encode(#[from] EncodeError),
    #[error("the device kept another value")]
    Rejected,
    #[error("the device didn't answer")]
    NoAnswer,
    #[error("the send queue is full")]
    Busy,
    #[error("the gateway is shutting down")]
    Shutdown,
}

impl WriteError {
    /// The error as the web UI knows it
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotWritable => "notWritable",
            Self::Encode(EncodeError::Invalid) => "invalid",
            Self::Encode(EncodeError::OutOfRange) => "outOfRange",
            Self::Encode(EncodeError::NotAStep) => "notAStep",
            Self::Encode(EncodeError::UnknownOption) => "unknownOption",
            Self::Rejected => "rejected",
            Self::NoAnswer => "noAnswer",
            Self::Busy => "busy",
            Self::Shutdown => "shutdown",
        }
    }
}

/// A value to write, and who waits for the outcome
struct Write {
    device: Device,
    param: u16,
    data: [u8; 2],
    /// Who asked for it, for the history
    source: Source,
    done: oneshot::Sender<Result<(), WriteError>>,
}

#[derive(Clone)]
pub struct Params {
    pub values: Arc<Mutex<Values>>,
    pub tx: broadcast::Sender<Arc<ParamUpdate>>,
    reads: Arc<Mutex<Reads>>,
    reads_tx: mpsc::UnboundedSender<Read>,
    /// Values younger than this aren't read again on demand
    max_age: Duration,
    writes_tx: mpsc::UnboundedSender<Write>,
    /// How long a device gets to take a written value
    write_settle: Duration,
    /// Keeps the values and changes in the history
    pub recorder: Recorder,
    /// The electricity meters, if there are any
    meters: Option<Arc<tokio::sync::Mutex<Meters>>>,
    /// The external sensors, if there are any
    sensors: Option<Arc<tokio::sync::Mutex<Sensors>>>,
    /// `[[heat_meter]]`: the external pair and the latest volume flow
    ext_heat: Option<Arc<tokio::sync::Mutex<ExtHeat>>>,
}

/// What the external pair's heat is worked out from, next to the sensors
struct ExtHeat {
    config: HeatMeterConfig,
    /// l/h, and when it came
    flow: Option<(f64, Instant)>,
    /// The heat was known last time: unknown is published once
    known: bool,
}

/// The volume flow is unknown after this long without a value
const FLOW_STALE: Duration = Duration::from_secs(120);

impl Params {
    /// Reads params on demand (a page of the web UI): those whose value is
    /// older than `max_age` and not being read already. Params without a
    /// value show as loading meanwhile.
    pub async fn read<'a>(&self, requested: impl IntoIterator<Item = (Device, &'a CatalogParam)>) {
        let now = Instant::now();
        let mut reading = Vec::new();
        {
            let mut reads = self.reads.lock().await;
            for (device, param) in requested {
                let read = (device, param.id);
                let fresh = reads
                    .last
                    .get(&read)
                    .is_some_and(|at| now.duration_since(*at) < self.max_age);
                if !param.read || fresh || !reads.pending.insert(read) {
                    continue;
                }
                if self.reads_tx.send(read).is_err() {
                    reads.pending.remove(&read);
                    continue;
                }
                reading.push((device, param));
            }
        }
        let mut updates = Vec::new();
        {
            let mut values = self.values.lock().await;
            for (device, param) in reading {
                match values.entry(device.key()).or_default().entry(param.name) {
                    Entry::Vacant(e) => {
                        e.insert(Param::Loading);
                    }
                    Entry::Occupied(mut e) if matches!(e.get(), Param::NoAnswer) => {
                        e.insert(Param::Loading);
                    }
                    Entry::Occupied(_) => continue,
                }
                updates.push(ParamUpdate {
                    device: device.into(),
                    param: param.into(),
                    value: Param::Loading,
                });
            }
        }
        for update in updates {
            let _ = self.tx.send(Arc::new(update));
        }
    }

    /// Writes `value` (as text: `21.5`, an enum's code, `06:00-22:00`) to
    /// `param` of `device`, then reads it back: done once the device reports
    /// the new value. `source` is who asked, for the history.
    pub async fn write(
        &self,
        device: Device,
        param: &CatalogParam,
        value: &str,
        source: Source,
    ) -> Result<(), WriteError> {
        if !param.write {
            return Err(WriteError::NotWritable);
        }
        let data = param.encode(value)?;
        let (done, outcome) = oneshot::channel();
        self.writes_tx
            .send(Write {
                device,
                param: param.id,
                data,
                source,
                done,
            })
            .map_err(|_| WriteError::Shutdown)?;
        outcome.await.unwrap_or(Err(WriteError::Shutdown))
    }

    /// The known value of `param`, if it is recent: then it can be trusted
    /// to be what the device holds.
    async fn recent_value(&self, device: Device, param: &CatalogParam) -> Option<Value> {
        let fresh = self
            .reads
            .lock()
            .await
            .last
            .get(&(device, param.id))
            .is_some_and(|at| at.elapsed() < self.max_age);
        if !fresh {
            return None;
        }
        match self
            .values
            .lock()
            .await
            .get(&device.key())?
            .get(&param.name)?
        {
            Param::Value(value, ..) => value.clone(),
            _ => None,
        }
    }

    /// The value a device holds changed (written by someone): reads it once
    /// the device took it, whatever the age of the known value.
    fn reread(&self, device: Device, catalog: Arc<Catalog>, param: u16) {
        let params = self.clone();
        tokio::spawn(async move {
            let Some(param) = catalog.param_by_id(param) else {
                return;
            };
            sleep(params.write_settle).await;
            params.reads.lock().await.last.remove(&(device, param.id));
            params.read([(device, param)]).await;
        });
    }

    /// A param still waiting for its value gets no answer.
    async fn no_answer(&self, device: Device, param: ParamInfo) {
        {
            let mut values = self.values.lock().await;
            let Some(value) = values
                .get_mut(&device.key())
                .and_then(|values| values.get_mut(&param.name))
            else {
                return;
            };
            if !matches!(value, Param::Loading) {
                return;
            }
            *value = Param::NoAnswer;
        }
        let _ = self.tx.send(Arc::new(ParamUpdate {
            device: device.into(),
            param,
            value: Param::NoAnswer,
        }));
    }
}

pub async fn cmd(config: Config, catalog: Catalog) -> Result<(), Box<dyn std::error::Error>> {
    if config.home_assistant.enabled {
        check_no_legacy_entities(&config).await?;
    }
    let catalog = Arc::new(catalog);
    let can = Arc::new(CanDriver::new(&config.can.interface));
    let (params_tx, _) = broadcast::channel(100); // FIXME size?
    let (reads_tx, reads_rx) = mpsc::unbounded_channel();
    let (writes_tx, writes_rx) = mpsc::unbounded_channel();
    let (recorder, history) = if config.history.enabled {
        info!("Keeping the history in {}", config.history.path.display());
        let (recorder, history) = history::start(&config, catalog.clone())?;
        (recorder, Some(history))
    } else {
        (Recorder::disabled(), None)
    };
    let meters = if config.meter.is_empty() {
        None
    } else {
        // a counter made from the power goes on where it stopped
        let mut counters = HashMap::new();
        if let Some(history) = &history {
            for m in config.meter.iter().filter(|m| m.energy.is_none()) {
                let device = meter::series_device(&m.id);
                match history.last_counter(&device, "energy").await {
                    Ok(Some(wh)) => {
                        counters.insert(m.id.clone(), wh as f64);
                    }
                    Ok(None) => {}
                    Err(e) => warn!("Meter {}: can't read its last counter: {e}", m.id),
                }
            }
        }
        let meters = Meters::new(&config.meter, |id| counters.get(id).copied());
        Some(Arc::new(tokio::sync::Mutex::new(meters)))
    };
    let params: Params = Params {
        values: Arc::new(Mutex::new(HashMap::new())),
        tx: params_tx,
        reads: Arc::default(),
        reads_tx,
        max_age: config.query.max_age,
        writes_tx,
        write_settle: config.query.write_settle,
        recorder: recorder.clone(),
        meters,
        sensors: (!config.sensor.is_empty())
            .then(|| Arc::new(tokio::sync::Mutex::new(Sensors::new(&config.sensor)))),
        ext_heat: config.heat_meter.first().cloned().map(|config| {
            Arc::new(tokio::sync::Mutex::new(ExtHeat {
                config,
                flow: None,
                known: false,
            }))
        }),
    };
    info!(
        "Publishing to the MQTT broker at {}:{}",
        config.mqtt.host, config.mqtt.port
    );
    let (publisher, commands) = Publisher::start(&config, can.watch_state()).await?;
    let publisher = Arc::new(publisher);
    let meter_client = publisher.client();
    let publisher_for_sensors = publisher.clone();
    let (queries_tx, queries_rx) = mpsc::unbounded_channel();
    tokio::spawn(recv_params(
        params.clone(),
        can.rx(),
        publisher.clone(),
        catalog.clone(),
        config.history.max_skew,
    ));
    tokio::spawn(read_params(
        params.clone(),
        reads_rx,
        config.query.timeout,
        catalog.clone(),
        can.clone(),
    ));
    tokio::spawn(write_commands(params.clone(), commands, catalog.clone()));
    tokio::spawn(write_params(
        params.clone(),
        writes_rx,
        config.query.timeout,
        catalog.clone(),
        can.clone(),
        publisher.clone(),
    ));
    tokio::spawn(query_params(
        params.clone(),
        queries_rx,
        config.query.timeout,
        catalog.clone(),
        can.clone(),
    ));
    let scanner = Arc::new(BusScanner::new(
        config.query.clone(),
        can.clone(),
        catalog.clone(),
        publisher,
        params.clone(),
        queries_tx,
    ));
    tokio::spawn(scanner.clone().start());
    if let Some(meters) = &params.meters {
        info!("Reading {} meter(s) from MQTT", config.meter.len());
        let sink = MeterSink(params.clone());
        tokio::spawn(meter::run(meter_client.clone(), meters.clone(), sink));
    }
    if let Some(sensors) = &params.sensors {
        let sink = SensorSink(params.clone(), publisher_for_sensors.clone());
        tokio::spawn(sensor::run(meter_client.clone(), sensors.clone(), sink));
    }
    if history.is_some() {
        tokio::spawn(read_device_months(params.clone(), catalog.clone()));
    }
    tokio::select! {
        () = run_server(
            &config.http,
            catalog.clone(),
            params,
            can,
            scanner,
            history,
            SensorsInfo::new(&config.sensor, config.heat_meter.first()),
        ) => {}
        () = shutdown_signal() => info!("Shutting down"),
    }
    recorder.shutdown().await;
    Ok(())
}

/// Waits for SIGTERM or Ctrl-C.
async fn shutdown_signal() {
    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
}

/// How long after the start the heat pump's monthly statistics are read
const DEVICE_MONTHS_DELAY: Duration = Duration::from_secs(60);
/// How often they are read again
const DEVICE_MONTHS_INTERVAL: Duration = Duration::from_secs(86400);

/// Reads the heat pump's monthly statistics once a day, so the history
/// keeps them beyond the 12 months the heat pump has.
async fn read_device_months(params: Params, catalog: Arc<Catalog>) {
    let words: Vec<&CatalogParam> = catalog
        .params
        .iter()
        .filter(|p| p.read && history::months::parse(&p.name).is_some())
        .collect();
    sleep(DEVICE_MONTHS_DELAY).await;
    loop {
        debug!("Reading the monthly statistics");
        params
            .read(words.iter().map(|p| (history::months::DEVICE, *p)))
            .await;
        sleep(DEVICE_MONTHS_INTERVAL).await;
    }
}

/// The params a device reads: see `selection`.
pub struct DeviceParams {
    pub device: Device,
    /// The IDs of all its params.
    pub params: Vec<u16>,
    /// The IDs of its published params.
    pub published: Vec<u16>,
    pub queries: Vec<Query>,
}

/// How far apart the first reads of the settings are: one pass at the start
/// finds the changes made while thermagate wasn't running, without a burst
const SETTINGS_SPACING: Duration = Duration::from_secs(1);

impl DeviceParams {
    pub fn new(device: Device, catalog: &Catalog, query: &QueryConfig) -> Self {
        let mut params = Self {
            device,
            params: Vec::new(),
            published: Vec::new(),
            queries: Vec::new(),
        };
        let mut settings = 0;
        for (param, tier) in selection::selection(catalog, device) {
            params.params.push(param.id);
            if tier.published() {
                params.published.push(param.id);
            }
            let delay = if tier == Tier::Setting {
                settings += 1;
                SETTINGS_SPACING * settings
            } else {
                Duration::ZERO
            };
            params.queries.push(Query {
                device,
                param: param.id,
                interval: tier.interval(query),
                delay,
                tier,
            });
        }
        params
    }
}

/// Fails if Home Assistant still has the entities of thermagate 0.2:
/// announcing the new ones would give them other entity IDs (`…_2`).
async fn check_no_legacy_entities(config: &Config) -> Result<(), Box<dyn std::error::Error>> {
    info!("Checking for Home Assistant entities of thermagate 0.2");
    let client = loop {
        match migrate_hass::connect(&config.mqtt, "check").await {
            Ok(client) => break client,
            Err(e) => warn!("{e}, retrying"),
        }
    };
    let entities = migrate_hass::find_legacy_entities(
        &client,
        &config.home_assistant.discovery_prefix,
        &migrate_hass::legacy_node_id(config),
    )
    .await;
    client.disconnect().await;
    let count = entities?.len();
    if count > 0 {
        return Err(format!(
            "Found {count} Home Assistant entities of thermagate 0.2. Stop here and run \
             `thermagate migrate-hass` first, so the new entities keep their entity IDs and history."
        )
        .into());
    }
    Ok(())
}

/// A param to query regularly.
pub struct Query {
    pub device: Device,
    pub param: u16,
    pub interval: Duration,
    /// How long after it arrives it is queried first
    pub delay: Duration,
    pub tier: Tier,
}

/// Queries every param at its interval, starting when it arrives. Requests
/// are sent one at a time; a slow bus delays the next ones instead of
/// sending them in bursts.
async fn query_params(
    params: Params,
    mut new: mpsc::UnboundedReceiver<Query>,
    timeout: Duration,
    catalog: Arc<Catalog>,
    can: Arc<CanDriver>,
) {
    let mut queries = Vec::new();
    let mut due: BinaryHeap<Reverse<(Instant, usize)>> = BinaryHeap::new();
    let mut open = true;
    loop {
        let next = due.peek().map(|Reverse((at, _))| *at);
        tokio::select! {
            query = new.recv(), if open => match query {
                Some(query) => {
                    due.push(Reverse((Instant::now() + query.delay, queries.len())));
                    queries.push(query);
                }
                None => open = false,
            },
            () = sleep_until(next.unwrap_or_else(Instant::now)), if next.is_some() => {
                let Some(Reverse((at, index))) = due.pop() else {
                    continue;
                };
                let query: &Query = &queries[index];
                let param: &CatalogParam = catalog
                    .param_by_id(query.param)
                    .expect("queries come from the catalog");
                debug!("Requesting {}/{}", query.device.name(), param.name);
                match can.get(query.device, param, timeout).await {
                    Err(GetError::Shutdown) => return,
                    Err(GetError::QueueFull) => {
                        warn!("Send queue is full")
                    }
                    // settings a device doesn't have are asked for again and again
                    Err(GetError::Timeout) if query.tier == Tier::Setting => {
                        debug!("Timeout while getting parameter {}.{param}", query.device);
                        params.no_answer(query.device, param.into()).await;
                    }
                    Err(GetError::Timeout) => {
                        warn!("Timeout while getting parameter {}.{param}", query.device);
                        params.no_answer(query.device, param.into()).await;
                    }
                    Ok(_) => {}
                }
                let next = at.max(Instant::now()) + query.interval;
                due.push(Reverse((next, index)));
            }
            else => return,
        }
    }
}

/// Reads the params asked for on demand, one after the other.
async fn read_params(
    params: Params,
    mut reads: mpsc::UnboundedReceiver<Read>,
    timeout: Duration,
    catalog: Arc<Catalog>,
    can: Arc<CanDriver>,
) {
    while let Some((device, id)) = reads.recv().await {
        let param: &CatalogParam = catalog
            .param_by_id(id)
            .expect("reads come from the catalog");
        debug!("Reading {}/{}", device.name(), param.name);
        let result = can.get(device, param, timeout).await;
        params.reads.lock().await.pending.remove(&(device, id));
        match result {
            Err(GetError::Shutdown) => return,
            Err(GetError::QueueFull) => warn!("Send queue is full"),
            Err(GetError::Timeout) => {
                debug!("Timeout while reading parameter {device}.{param}");
                params.no_answer(device, param.into()).await;
            }
            Ok(_) => {}
        }
    }
}

/// Writes the values set in Home Assistant.
async fn write_commands(
    params: Params,
    mut commands: Commands<mqtt::Write>,
    catalog: Arc<Catalog>,
) {
    while let Some(command) = commands.recv().await {
        let params = params.clone();
        let catalog = catalog.clone();
        // one at a time is the queue's business: the next command needn't wait here
        tokio::spawn(async move {
            let Some(param) = catalog.param_by_id(command.param) else {
                return;
            };
            if let Err(e) = params
                .write(command.device, param, &command.value, Source::HomeAssistant)
                .await
            {
                warn!(
                    "Can't write {:?} to {}/{}: {e}",
                    command.value, command.device, param.name
                );
            }
        });
    }
}

/// Writes the values asked for, one after the other: each is sent, then read
/// back. A write that doesn't take publishes the value the device holds
/// again, so a control in Home Assistant snaps back.
async fn write_params(
    params: Params,
    mut writes: mpsc::UnboundedReceiver<Write>,
    timeout: Duration,
    catalog: Arc<Catalog>,
    can: Arc<CanDriver>,
    publisher: Arc<Publisher>,
) {
    while let Some(write) = writes.recv().await {
        let param: &CatalogParam = catalog
            .param_by_id(write.param)
            .expect("writes come from the catalog");
        let result = write_param(&params, &write, param, timeout, &can).await;
        match &result {
            Ok(()) => info!("Wrote {}/{}", write.device, param.name),
            Err(e) => {
                warn!("Writing {}/{} failed: {e}", write.device, param.name);
                let current = match params
                    .values
                    .lock()
                    .await
                    .get(&write.device.key())
                    .and_then(|values| values.get(&param.name))
                {
                    Some(Param::Value(value, ..)) => value.clone(),
                    _ => None,
                };
                publisher.publish(write.device, param, current.as_ref());
            }
        }
        let shutdown = result == Err(WriteError::Shutdown);
        let _ = write.done.send(result);
        if shutdown {
            return;
        }
    }
}

async fn write_param(
    params: &Params,
    write: &Write,
    param: &CatalogParam,
    timeout: Duration,
    can: &CanDriver,
) -> Result<(), WriteError> {
    let wanted = param.decode(write.data);
    // the device holds it already: spare its memory the write
    if let Some(current) = params.recent_value(write.device, param).await
        && param.encode(&current.to_string()) == Ok(write.data)
    {
        debug!("{}/{} is {current} already", write.device, param.name);
        return Ok(());
    }
    debug!(
        "Setting {}/{} to {:02x} {:02x}",
        write.device, param.name, write.data[0], write.data[1]
    );
    // the value read back is this write's
    params
        .recorder
        .attribute(write.device, param.id, write.source);
    can.send(Message {
        sender: Device::TG,
        receiver: write.device,
        r#type: MessageType::Set,
        param: param.id,
        data: write.data,
    })
    .map_err(|e| match e {
        mpsc::error::TrySendError::Full(_) => WriteError::Busy,
        mpsc::error::TrySendError::Closed(_) => WriteError::Shutdown,
    })?;
    sleep(params.write_settle).await;
    match can.get(write.device, param, timeout).await {
        Ok(value) if value == wanted => Ok(()),
        Ok(_) => Err(WriteError::Rejected),
        Err(GetError::Timeout) => Err(WriteError::NoAnswer),
        Err(GetError::QueueFull) => Err(WriteError::Busy),
        Err(GetError::Shutdown) => Err(WriteError::Shutdown),
    }
}

/// A device of values thermagate makes itself (derived values, meters) in
/// the web API
fn pseudo_device(name: &str) -> web::Device {
    web::Device {
        id: 0,
        name: name.to_owned(),
    }
}

impl Params {
    /// A derived value came out: keeps it like a param's value, records and
    /// publishes it
    async fn derived(&self, def: &'static Derived, t: i64, value: f64, publisher: &Publisher) {
        self.recorder.derived(def, t, value);
        publisher.publish_derived(def.name, Some(value));
        self.pseudo(derived::DEVICE, def.name, Some(value), def.scale)
            .await;
        // the heat the live COPs are made of
        let Some(meters) = &self.meters else {
            return;
        };
        let (cops, now_def, run_def) = {
            let mut meters = meters.lock().await;
            let now = meters.now();
            if def.name == meters.heat_series() {
                (
                    meters.cop.heat(value, now),
                    &derived::COP,
                    &derived::COP_RUN,
                )
            } else if std::ptr::eq(def, &derived::HEAT_POWER_EXT) {
                (
                    meters.cop_ext.heat(value, now),
                    &derived::COP_EXT,
                    &derived::COP_RUN_EXT,
                )
            } else {
                return;
            }
        };
        for (def, cop, record) in [
            (now_def, cops.now, true),
            // the last run's only shows: a run is recorded while it lasts
            (run_def, cops.run, cops.running),
        ] {
            if let Some(cop) = cop.filter(|_| record) {
                self.recorder.derived(def, t, cop);
            }
            publisher.publish_derived(def.name, cop);
            self.pseudo(derived::DEVICE, def.name, cop, def.scale).await;
        }
    }

    /// The RoCon's volume flow came (l/h): the external pair's heat goes on
    /// from it
    async fn flow(&self, liters_per_hour: f64, publisher: &Publisher) {
        let Some(ext) = &self.ext_heat else {
            return;
        };
        ext.lock().await.flow = Some((liters_per_hour, Instant::now()));
        self.ext_heat(publisher).await;
    }

    /// The external pair's delta T and heat, from its sensors and the
    /// RoCon's volume flow; unknown while one of them is
    async fn ext_heat(&self, publisher: &Publisher) {
        let (Some(ext), Some(sensors)) = (&self.ext_heat, &self.sensors) else {
            return;
        };
        let (flow, feed, return_, was_known) = {
            let ext = ext.lock().await;
            let sensors = sensors.lock().await;
            (
                ext.flow
                    .filter(|(_, at)| at.elapsed() <= FLOW_STALE)
                    .map(|(flow, _)| flow),
                sensors.value(&ext.config.feed),
                sensors.value(&ext.config.return_),
                ext.known,
            )
        };
        let t = history::unix_now();
        let delta = feed.zip(return_).map(|(feed, return_)| feed - return_);
        let heat = flow
            .zip(feed.zip(return_))
            .map(|(flow, (feed, return_))| derived::heat_kw(flow, feed, return_));
        ext.lock().await.known = heat.is_some();
        if heat.is_none() && !was_known {
            return;
        }
        for (def, value) in [
            (&derived::DELTA_T_EXT, delta),
            (&derived::HEAT_POWER_EXT, heat),
        ] {
            match value {
                Some(value) => self.derived(def, t, value, publisher).await,
                None => {
                    publisher.publish_derived(def.name, None);
                    self.pseudo(derived::DEVICE, def.name, None, def.scale)
                        .await;
                }
            }
        }
    }

    /// A value the live COPs depend on came: the compressor's or the mode
    async fn cop_condition(&self, device: Device, param: &CatalogParam, value: Option<&Value>) {
        let Some(meters) = &self.meters else {
            return;
        };
        let state = match (device, param.name.as_str(), value) {
            (Device::Outdoor, "status_compressor", Some(Value::Bool(on))) => Ok(*on),
            (Device::HG1, "mode", Some(Value::Enum16(_, code))) => {
                Err(code.is_some_and(|c| c.as_str() == "Defrost"))
            }
            _ => return,
        };
        let mut meters = meters.lock().await;
        let now = meters.now();
        match state {
            Ok(on) => {
                meters.cop.compressor(on, now);
                meters.cop_ext.compressor(on, now);
            }
            Err(defrost) => {
                meters.cop.mode(defrost, now);
                meters.cop_ext.mode(defrost, now);
            }
        }
    }

    /// Keeps a value of a pseudo device like a param's value and sends it
    /// to the web clients; `None` is unknown
    async fn pseudo(&self, device: &str, name: &str, value: Option<f64>, scale: u32) {
        let raw = value.map_or(0, |v| (v * 10f64.powi(scale as i32)).round() as i64);
        let received = Param::Value(
            value.map(|_| Value::Dec(Decimal::new(raw, scale))),
            SystemTime::now(),
            (raw.clamp(i16::MIN.into(), i16::MAX.into()) as i16).to_be_bytes(),
        );
        let name = Intern::from_ref(name);
        self.values
            .lock()
            .await
            .entry(device.to_owned())
            .or_default()
            .insert(name, received.clone());
        let _ = self.tx.send(Arc::new(ParamUpdate {
            device: pseudo_device(device),
            param: ParamInfo { id: 0, name },
            value: received,
        }));
    }
}

/// The sensors' live values go to the device "sensor", their readings to
/// the history
struct SensorSink(Params, Arc<Publisher>);

impl sensor::Sink for SensorSink {
    async fn update(&self, id: &str, value: Option<f64>) {
        self.0
            .pseudo(sensor::DEVICE, id, value, sensor::SCALE)
            .await;
        let pair = match &self.0.ext_heat {
            Some(ext) => {
                let ext = ext.lock().await;
                id == ext.config.feed || id == ext.config.return_
            }
            None => false,
        };
        if pair {
            self.0.ext_heat(&self.1).await;
        }
    }

    fn record(&self, id: &str, value: f64) {
        self.0.recorder.sensor(id, value);
    }
}

/// The meters' live values go to the device "meter", their readings to the
/// history
struct MeterSink(Params);

impl meter::Sink for MeterSink {
    async fn update(&self, values: Vec<(String, Option<f64>, u32)>) {
        for (name, value, scale) in values {
            self.0.pseudo(meter::DEVICE, &name, value, scale).await;
        }
    }

    fn record(&self, id: &str, watts: Option<f64>, watt_hours: Option<f64>) {
        self.0.recorder.meter(id, watts, watt_hours);
    }
}

async fn recv_params(
    params: Params,
    mut rx: broadcast::Receiver<ReceivedMessage>,
    publisher: Arc<Publisher>,
    catalog: Arc<Catalog>,
    max_skew: Duration,
) {
    let queried = selection::all(&catalog)
        .map(|(device, param, _)| (device, param.id))
        .collect();
    let (mut pairer, _) = derived::Pairer::new(&catalog, &queried);
    let max_skew = max_skew.as_secs() as i64;
    while let Ok(message) = rx.recv().await {
        let Some((param, value)) = message.decode_param(&catalog) else {
            continue;
        };
        if message.sender.is_other() {
            continue;
        }
        match message.r#type {
            MessageType::Request => {
                let waiting = match params
                    .values
                    .lock()
                    .await
                    .entry(message.receiver.key())
                    .or_default()
                    .entry(param.name)
                {
                    Entry::Vacant(e) => {
                        e.insert(Param::Loading);
                        true
                    }
                    Entry::Occupied(e) => matches!(e.get(), Param::Loading),
                };
                if waiting {
                    let params = params.clone();
                    let device = message.receiver;
                    let param = param.into();
                    tokio::spawn(async move {
                        tokio::time::sleep(ANSWER_TIMEOUT).await;
                        params.no_answer(device, param).await;
                    });
                }
            }
            MessageType::Response => {
                params
                    .recorder
                    .record(message.sender, param.id, message.data);
                let received = Param::Value(value.clone(), SystemTime::now(), message.data);
                params
                    .values
                    .lock()
                    .await
                    .entry(message.sender.key())
                    .or_default()
                    .insert(param.name, received.clone());
                params
                    .reads
                    .lock()
                    .await
                    .last
                    .insert((message.sender, param.id), Instant::now());
                publisher.publish(message.sender, param, value.as_ref());
                params
                    .cop_condition(message.sender, param, value.as_ref())
                    .await;
                let _ = params.tx.send(Arc::new(ParamUpdate {
                    device: message.sender.into(),
                    param: param.into(),
                    value: received,
                }));
                if let Some(raw) = value.as_ref().and_then(history::raw) {
                    let value = raw as f64 / 10f64.powi(history::scale(param) as i32);
                    let t = history::unix_now();
                    for (def, t, value) in
                        pairer.sample(message.sender, param.id, value, t, max_skew)
                    {
                        params.derived(def, t, value, &publisher).await;
                    }
                    if message.sender == Device::HG1 && param.name.as_str() == "volume_flow" {
                        params.flow(value, &publisher).await;
                    }
                }
            }
            // someone else changed a value: read what the device took
            MessageType::Set if message.sender != Device::TG => {
                params
                    .recorder
                    .attribute(message.receiver, param.id, Source::Bus);
                params.reread(message.receiver, catalog.clone(), param.id);
            }
            // Ignore other message types
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_read_one_after_the_other() {
        let catalog = Catalog::load().unwrap();
        let config = Config::from_toml("").unwrap();
        let hg1 = DeviceParams::new(Device::HG1, &catalog, &config.query);
        let delays: Vec<Duration> = hg1
            .queries
            .iter()
            .filter(|q| q.tier == Tier::Setting)
            .map(|q| q.delay)
            .collect();
        assert!(delays.len() > 100);
        assert!(delays.windows(2).all(|w| w[1] == w[0] + SETTINGS_SPACING));
        assert!(
            hg1.queries
                .iter()
                .filter(|q| q.tier != Tier::Setting)
                .all(|q| q.delay.is_zero())
        );
        let interval = |name: &str| {
            let id = catalog.param_by_name(name).unwrap().id;
            hg1.queries.iter().find(|q| q.param == id).unwrap().interval
        };
        assert_eq!(interval("mode"), Duration::from_secs(10));
        assert_eq!(interval("volume_flow"), Duration::from_secs(30));
        assert_eq!(interval("hot_water_hysteresis"), Duration::from_secs(3600));
        assert!(
            hg1.published
                .contains(&catalog.param_by_name("operating_mode").unwrap().id)
        );
        assert!(
            !hg1.published
                .contains(&catalog.param_by_name("hot_water_hysteresis").unwrap().id)
        );
    }

    #[test]
    fn param_json() {
        let json = |p: Param| serde_json::to_string(&p).unwrap();
        assert_eq!(json(Param::Loading), r#""Loading""#);
        assert_eq!(json(Param::NoAnswer), r#""NoAnswer""#);
        let at = UNIX_EPOCH + Duration::from_millis(1_766_000_000_123);
        assert_eq!(
            json(Param::Value(None, at, [0x01, 0x04])),
            r#"{"Value":null,"at":1766000000123,"raw":[1,4]}"#
        );
    }

    fn params(max_age: Duration) -> (Params, mpsc::UnboundedReceiver<Read>) {
        let (params, reads, writes) = params_with_writes(max_age);
        std::mem::forget(writes);
        (params, reads)
    }

    fn params_with_writes(
        max_age: Duration,
    ) -> (
        Params,
        mpsc::UnboundedReceiver<Read>,
        mpsc::UnboundedReceiver<Write>,
    ) {
        let (tx, _) = broadcast::channel(10);
        let (reads_tx, reads_rx) = mpsc::unbounded_channel();
        let (writes_tx, writes_rx) = mpsc::unbounded_channel();
        let params = Params {
            values: Arc::default(),
            tx,
            reads: Arc::default(),
            reads_tx,
            max_age,
            writes_tx,
            write_settle: Duration::ZERO,
            recorder: Recorder::disabled(),
            meters: None,
            sensors: None,
            ext_heat: None,
        };
        (params, reads_rx, writes_rx)
    }

    #[tokio::test]
    async fn write_refusals() {
        let catalog = Catalog::load().unwrap();
        let (params, _reads, mut writes) = params_with_writes(Duration::from_secs(60));
        let outside = catalog.param_by_name("outside_temp").unwrap();
        assert_eq!(
            params.write(Device::HG1, outside, "10", Source::Web).await,
            Err(WriteError::NotWritable)
        );
        let feed = catalog.param_by_name("max_feed_temp").unwrap();
        assert_eq!(
            params.write(Device::HC1, feed, "25.5", Source::Web).await,
            Err(WriteError::Encode(EncodeError::NotAStep))
        );
        assert!(writes.try_recv().is_err());

        // a valid value is queued with its data
        let pending = tokio::spawn({
            let params = params.clone();
            async move {
                let catalog = Catalog::load().unwrap();
                let feed = catalog.param_by_name("max_feed_temp").unwrap();
                params.write(Device::HC1, feed, "26", Source::Web).await
            }
        });
        let write = writes.recv().await.unwrap();
        assert_eq!((write.device, write.data), (Device::HC1, [0x01, 0x04]));
        write.done.send(Err(WriteError::Rejected)).unwrap();
        assert_eq!(pending.await.unwrap(), Err(WriteError::Rejected));
    }

    #[tokio::test]
    async fn write_skips_unchanged() {
        let catalog = Catalog::load().unwrap();
        let feed = catalog.param_by_name("max_feed_temp").unwrap();
        let (params, _reads) = params(Duration::from_secs(60));
        params
            .values
            .lock()
            .await
            .entry(Device::HC1.key())
            .or_default()
            .insert(
                feed.name,
                Param::Value(feed.decode([0x01, 0x04]), SystemTime::now(), [0x01, 0x04]),
            );
        params
            .reads
            .lock()
            .await
            .last
            .insert((Device::HC1, feed.id), Instant::now());
        // no CAN bus here: a write that went out would fail
        let can = CanDriver::new("thermagate-test-none");
        let (done, _) = oneshot::channel();
        let write = Write {
            device: Device::HC1,
            param: feed.id,
            data: [0x01, 0x04],
            source: Source::Web,
            done,
        };
        let timeout = Duration::from_millis(10);
        assert_eq!(
            write_param(&params, &write, feed, timeout, &can).await,
            Ok(())
        );

        // an old value isn't trusted: this one goes out (and isn't answered)
        params.reads.lock().await.last.clear();
        assert_ne!(
            write_param(&params, &write, feed, timeout, &can).await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn read_on_demand() {
        let catalog = Catalog::load().unwrap();
        let param = catalog.param_by_name("outside_temp").unwrap();
        let (params, mut reads) = params(Duration::from_secs(60));
        let mut updates = params.tx.subscribe();

        params.read([(Device::HG1, param)]).await;
        assert_eq!(reads.try_recv().unwrap(), (Device::HG1, param.id));
        assert!(matches!(updates.try_recv().unwrap().value, Param::Loading));

        // already being read
        params.read([(Device::HG1, param)]).await;
        assert!(reads.try_recv().is_err());

        // read recently
        {
            let mut r = params.reads.lock().await;
            r.pending.clear();
            r.last.insert((Device::HG1, param.id), Instant::now());
        }
        params.read([(Device::HG1, param)]).await;
        assert!(reads.try_recv().is_err());

        // too old
        let (params, mut reads) = self::params(Duration::ZERO);
        params
            .reads
            .lock()
            .await
            .last
            .insert((Device::HG1, param.id), Instant::now());
        params.read([(Device::HG1, param)]).await;
        assert!(reads.try_recv().is_ok());
    }

    #[tokio::test]
    async fn no_answer_only_while_loading() {
        let catalog = Catalog::load().unwrap();
        let param = catalog.param_by_name("outside_temp").unwrap();
        let (params, _reads) = params(Duration::from_secs(60));
        params.read([(Device::HG1, param)]).await;
        params.no_answer(Device::HG1, param.into()).await;
        let state = |params: &Params| {
            let params = params.clone();
            async move { params.values.lock().await["hg1"][&param.name].clone() }
        };
        assert!(matches!(state(&params).await, Param::NoAnswer));
        params.values.lock().await.get_mut("hg1").unwrap().insert(
            param.name,
            Param::Value(None, SystemTime::now(), [0x80, 0x00]),
        );
        params.no_answer(Device::HG1, param.into()).await;
        assert!(matches!(state(&params).await, Param::Value(None, ..)));
    }
}
