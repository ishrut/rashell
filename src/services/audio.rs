//! Audio through PipeWire (the `pipewire` crate, no `wpctl`).
//!
//! A thread runs a PipeWire main loop that follows the graph:
//!
//! - nodes: sinks and sources (devices) and application streams, with
//!   their volume and mute from their `Props` param;
//! - devices: their `Route` params, where the hardware volume of a sink or
//!   source lives;
//! - links: which device a stream plays to or records from, and who uses a
//!   camera or captures the screen;
//! - the `default` metadata: the default sink and source.
//!
//! Volumes are set like wireplumber's mixer does: on the device's route
//! when the node belongs to a device, on the node's `Props` otherwise. They
//! are read from the node's `Props`, which follow the route: some devices
//! (Bluetooth) never send their route again after a change.
//! PipeWire volumes are linear, the API shows them cubic like `wpctl` and
//! pavucontrol.
//!
//! The state is published into [`Shared`] after every change (batched by a
//! short timer). Commands come in over a [`pipewire::channel`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Cursor;
use std::rc::Rc;
use std::time::Duration;

use pipewire as pw;
use pw::device::{Device, DeviceListener};
use pw::link::{Link, LinkListener};
use pw::metadata::{Metadata, MetadataListener};
use pw::node::{Node, NodeListener, NodeState};
use pw::spa::param::ParamType;
use pw::spa::pod::deserialize::PodDeserializer;
use pw::spa::pod::serialize::PodSerializer;
use pw::spa::pod::{Object, Pod, Property, PropertyFlags, Value, ValueArray};
use pw::spa::sys as spa;
use pw::types::ObjectType;
use crate::widgets::kit::api::audio::{Audio, AudioAction, Device as ApiDevice, Direction, Stream, Target};

use super::Shared;

/// Commands for the audio thread.
#[derive(Clone)]
pub struct Handle(Option<pw::channel::Sender<AudioAction>>);

impl Handle {
    /// Sends an action to PipeWire. `Err` when the audio thread isn't running.
    pub fn act(&self, action: AudioAction) -> Result<(), String> {
        let sender = self.0.as_ref().ok_or("PipeWire is unavailable")?;
        sender.send(action).map_err(|_| "PipeWire is unavailable".to_string())
    }
}

/// Starts following PipeWire.
pub fn start(shared: Shared) -> Handle {
    let (tx, rx) = pw::channel::channel::<AudioAction>();
    super::spawn("audio", move || {
        pw::init();
        let mut rx = rx;
        loop {
            match run(&shared, rx) {
                Ok(returned) => rx = returned,
                Err(e) => {
                    crate::core::log::warn!("audio disabled: {e}");
                    return;
                }
            }
            shared.lock().audio = Audio::default();
            // PipeWire restarted or isn't up yet
            std::thread::sleep(Duration::from_secs(2));
        }
    });
    Handle(Some(tx))
}

/// A node of interest.
struct NodeEntry {
    proxy: Rc<Node>,
    _listener: NodeListener,
    class: String,
    name: String,
    description: String,
    app: String,
    title: String,
    serial: Option<String>,
    device: Option<u32>,
    /// `card.profile.device`: the route of the device the node belongs to.
    card_device: Option<i32>,
    /// Linear volume of each channel.
    volumes: Vec<f32>,
    muted: bool,
    running: bool,
}

struct DeviceEntry {
    proxy: Rc<Device>,
    _listener: DeviceListener,
    /// The active routes, where the volume of device nodes lives.
    routes: Vec<Route>,
}

struct Route {
    index: i32,
    /// `card.profile.device` of the node it belongs to.
    device: i32,
    volumes: Option<Vec<f32>>,
    mute: Option<bool>,
}

#[derive(Default)]
struct Graph {
    nodes: HashMap<u32, NodeEntry>,
    devices: HashMap<u32, DeviceEntry>,
    /// Link id → (output node, input node).
    links: HashMap<u32, (u32, u32, Link, LinkListener)>,
    default_metadata: Option<(Rc<Metadata>, MetadataListener)>,
    default_sink: Option<String>,
    default_source: Option<String>,
    dirty: bool,
}

const SINK: &str = "Audio/Sink";
const SOURCE: &str = "Audio/Source";
const PLAYBACK: &str = "Stream/Output/Audio";
const RECORD: &str = "Stream/Input/Audio";
const VIDEO_SOURCE: &str = "Video/Source";
const VIDEO_STREAM: &str = "Stream/Input/Video";

/// A change to make once the graph is no longer borrowed: PipeWire emits
/// the resulting events synchronously, and their handlers borrow the graph.
enum Op {
    NodeParam(Rc<Node>, ParamType, Vec<u8>),
    DeviceParam(Rc<Device>, ParamType, Vec<u8>),
    Metadata(Rc<Metadata>, u32, &'static str, &'static str, String),
}

impl Op {
    fn run(self) {
        match self {
            Op::NodeParam(node, kind, bytes) => {
                if let Some(pod) = Pod::from_bytes(&bytes) {
                    node.set_param(kind, 0, pod);
                }
            }
            Op::DeviceParam(device, kind, bytes) => {
                if let Some(pod) = Pod::from_bytes(&bytes) {
                    device.set_param(kind, 0, pod);
                }
            }
            Op::Metadata(metadata, subject, key, kind, value) => metadata.set_property(subject, key, Some(kind), Some(&value)),
        }
    }
}

fn interesting(class: &str) -> bool {
    matches!(class, SINK | SOURCE | PLAYBACK | RECORD | VIDEO_SOURCE | VIDEO_STREAM)
}

/// Linear to perceived (cubic) volume.
fn perceived(linear: f32) -> f32 {
    linear.max(0.0).cbrt()
}

fn linear(perceived: f32) -> f32 {
    perceived.max(0.0).powi(3)
}

/// `{"name": "..."}` of the default metadata.
fn json_name(value: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(value).ok()?;
    value.get("name")?.as_str().map(String::from)
}

impl Graph {
    fn snapshot(&self) -> Audio {
        let average = |v: &[f32]| if v.is_empty() { 0.0 } else { v.iter().sum::<f32>() / v.len() as f32 };
        let device = |id: u32, n: &NodeEntry, default: &Option<String>| {
            let (volumes, muted) = self.levels(n);
            ApiDevice {
                id,
                name: n.name.clone(),
                description: if n.description.is_empty() { n.name.clone() } else { n.description.clone() },
                volume: perceived(average(volumes)),
                muted,
                is_default: default.as_deref() == Some(n.name.as_str()),
            }
        };
        let mut audio = Audio { available: true, ..Default::default() };
        let mut ids: Vec<&u32> = self.nodes.keys().collect();
        ids.sort();
        for &id in ids {
            let n = &self.nodes[&id];
            match n.class.as_str() {
                SINK => audio.sinks.push(device(id, n, &self.default_sink)),
                SOURCE => audio.sources.push(device(id, n, &self.default_source)),
                PLAYBACK | RECORD => {
                    let direction = if n.class == PLAYBACK { Direction::Playback } else { Direction::Record };
                    let device = self.links.values().find_map(|(out, input, ..)| match direction {
                        Direction::Playback if *out == id => Some(*input),
                        Direction::Record if *input == id => Some(*out),
                        _ => None,
                    });
                    audio.streams.push(Stream {
                        id,
                        direction,
                        app: if n.app.is_empty() { n.name.clone() } else { n.app.clone() },
                        title: n.title.clone(),
                        volume: perceived(average(&n.volumes)),
                        muted: n.muted,
                        active: n.running,
                        device,
                    });
                }
                VIDEO_STREAM if n.running => {
                    // a camera has a device, a screen cast doesn't
                    let source = self.links.values().find_map(|(out, input, ..)| (*input == id).then_some(*out));
                    let camera = source.and_then(|s| self.nodes.get(&s)).is_some_and(|s| s.device.is_some());
                    let app = if n.app.is_empty() { n.name.clone() } else { n.app.clone() };
                    let list = if camera { &mut audio.camera_users } else { &mut audio.screen_users };
                    if !list.contains(&app) {
                        list.push(app);
                    }
                }
                _ => {}
            }
        }
        audio
    }

    /// The linear volumes and mute of a node: its `Props`, which follow its
    /// device's route, or the route until the node's `Props` came.
    fn levels<'a>(&'a self, node: &'a NodeEntry) -> (&'a [f32], bool) {
        if !node.volumes.is_empty() {
            return (&node.volumes, node.muted);
        }
        let route = self.route(node);
        (route.and_then(|r| r.volumes.as_deref()).unwrap_or(&[]), route.and_then(|r| r.mute).unwrap_or(node.muted))
    }

    /// The route of a device node.
    fn route(&self, node: &NodeEntry) -> Option<&Route> {
        let (device, card) = node.device.zip(node.card_device)?;
        self.devices.get(&device)?.routes.iter().find(|r| r.device == card)
    }

    /// The node a target means.
    fn resolve(&self, target: &Target) -> Option<u32> {
        let default = |class: &str, name: &Option<String>| {
            self.nodes.iter().find(|(_, n)| n.class == class && name.as_deref() == Some(n.name.as_str())).map(|(id, _)| *id)
        };
        match target {
            Target::DefaultSink => default(SINK, &self.default_sink),
            Target::DefaultSource => default(SOURCE, &self.default_source),
            Target::Node(id) => self.nodes.contains_key(id).then_some(*id),
        }
    }

    /// Sets the linear volumes and mute of a node: on its device's route,
    /// or on the node.
    fn set(&self, id: u32, volumes: Option<Vec<f32>>, mute: Option<bool>) -> Result<Op, String> {
        let node = self.nodes.get(&id).ok_or("no such audio node")?;
        let channels = node.volumes.len().max(1);
        let volumes = volumes.map(|v| if v.len() == 1 { vec![v[0]; channels] } else { v });
        let mut props = Vec::new();
        if let Some(volumes) = volumes {
            props.push(Property { key: spa::SPA_PROP_channelVolumes, flags: PropertyFlags::empty(), value: Value::ValueArray(ValueArray::Float(volumes)) });
        }
        if let Some(mute) = mute {
            props.push(Property { key: spa::SPA_PROP_mute, flags: PropertyFlags::empty(), value: Value::Bool(mute) });
        }
        let route = node.device.zip(node.card_device).and_then(|(device, card)| {
            let entry = self.devices.get(&device)?;
            let route = entry.routes.iter().find(|r| r.device == card)?;
            Some((entry, route.index, card))
        });
        match route {
            Some((device, index, card)) => {
                let props = Value::Object(Object { type_: spa::SPA_TYPE_OBJECT_Props, id: spa::SPA_PARAM_Route, properties: props });
                let route = Value::Object(Object {
                    type_: spa::SPA_TYPE_OBJECT_ParamRoute,
                    id: spa::SPA_PARAM_Route,
                    properties: vec![
                        Property { key: spa::SPA_PARAM_ROUTE_index, flags: PropertyFlags::empty(), value: Value::Int(index) },
                        Property { key: spa::SPA_PARAM_ROUTE_device, flags: PropertyFlags::empty(), value: Value::Int(card) },
                        Property { key: spa::SPA_PARAM_ROUTE_props, flags: PropertyFlags::empty(), value: props },
                        Property { key: spa::SPA_PARAM_ROUTE_save, flags: PropertyFlags::empty(), value: Value::Bool(true) },
                    ],
                });
                Ok(Op::DeviceParam(device.proxy.clone(), ParamType::Route, serialize(&route)?))
            }
            None => {
                let value = Value::Object(Object { type_: spa::SPA_TYPE_OBJECT_Props, id: spa::SPA_PARAM_Props, properties: props });
                Ok(Op::NodeParam(node.proxy.clone(), ParamType::Props, serialize(&value)?))
            }
        }
    }

    /// What to do for an action.
    fn act(&self, action: AudioAction) -> Result<Op, String> {
        let node = |target: &Target| self.resolve(target).ok_or_else(|| "no such audio device".to_string());
        let current = |id: u32| {
            let (volumes, muted) = self.levels(&self.nodes[&id]);
            (perceived(volumes.iter().copied().fold(0.0, f32::max)), muted)
        };
        match action {
            AudioAction::SetVolume(target, volume) => {
                let id = node(&target)?;
                self.set(id, Some(vec![linear(volume.clamp(0.0, 1.5))]), None)
            }
            AudioAction::ChangeVolume(target, step) => {
                let id = node(&target)?;
                let (volume, _) = current(id);
                self.set(id, Some(vec![linear((volume + step).clamp(0.0, 1.5))]), None)
            }
            AudioAction::SetMute(target, mute) => self.set(node(&target)?, None, Some(mute)),
            AudioAction::ToggleMute(target) => {
                let id = node(&target)?;
                self.set(id, None, Some(!current(id).1))
            }
            AudioAction::SetDefault(id) => {
                let n = self.nodes.get(&id).ok_or("no such audio device")?;
                let key = match n.class.as_str() {
                    SINK => "default.configured.audio.sink",
                    SOURCE => "default.configured.audio.source",
                    _ => return Err("not a device".into()),
                };
                let (metadata, _) = self.default_metadata.as_ref().ok_or("no default metadata")?;
                let value = serde_json::json!({ "name": n.name }).to_string();
                Ok(Op::Metadata(metadata.clone(), 0, key, "Spa:String:JSON", value))
            }
            AudioAction::MoveStream { stream, device } => {
                let target = self.nodes.get(&device).ok_or("no such audio device")?;
                let (metadata, _) = self.default_metadata.as_ref().ok_or("no default metadata")?;
                let object = target.serial.clone().unwrap_or_else(|| target.name.clone());
                Ok(Op::Metadata(metadata.clone(), stream, "target.object", "Spa:Id", object))
            }
        }
    }
}

fn serialize(value: &Value) -> Result<Vec<u8>, String> {
    PodSerializer::serialize(Cursor::new(Vec::new()), value).map(|(cursor, _)| cursor.into_inner()).map_err(|e| format!("{e:?}"))
}

/// `(volumes, mute)` of a `Props` object.
fn read_props(object: &Object) -> (Option<Vec<f32>>, Option<bool>) {
    let mut volumes = None;
    let mut mute = None;
    for prop in &object.properties {
        match (prop.key, &prop.value) {
            (spa::SPA_PROP_channelVolumes, Value::ValueArray(ValueArray::Float(v))) => volumes = Some(v.clone()),
            (spa::SPA_PROP_mute, Value::Bool(m)) => mute = Some(*m),
            _ => {}
        }
    }
    (volumes, mute)
}

fn deserialize(pod: &Pod) -> Option<Object> {
    match PodDeserializer::deserialize_any_from(pod.as_bytes()).ok()?.1 {
        Value::Object(object) => Some(object),
        _ => None,
    }
}

/// Follows PipeWire until the connection fails. Returns the command
/// receiver for the next attempt.
fn run(shared: &Shared, rx: pw::channel::Receiver<AudioAction>) -> Result<pw::channel::Receiver<AudioAction>, String> {
    let main_loop = pw::main_loop::MainLoopRc::new(None).map_err(|e| e.to_string())?;
    let context = pw::context::ContextRc::new(&main_loop, None).map_err(|e| e.to_string())?;
    let core = match context.connect_rc(None) {
        Ok(core) => core,
        Err(e) => {
            // not up yet: keep the receiver and try again
            crate::core::log::debug!("pipewire: {e}");
            return Ok(rx);
        }
    };
    let registry = core.get_registry_rc().map_err(|e| e.to_string())?;
    let graph = Rc::new(RefCell::new(Graph { dirty: true, ..Default::default() }));

    let weak_loop = main_loop.downgrade();
    let _core_listener = core
        .add_listener_local()
        .error(move |id, _seq, _res, message| {
            crate::core::log::debug!("pipewire error on {id}: {message}");
            if id == 0
                && let Some(main_loop) = weak_loop.upgrade()
            {
                main_loop.quit();
            }
        })
        .register();

    let registry_weak = registry.downgrade();
    let bind_graph = graph.clone();
    let _registry_listener = registry
        .add_listener_local()
        .global(move |global| {
            let Some(registry) = registry_weak.upgrade() else { return };
            let props = global.props;
            let id = global.id;
            match global.type_ {
                ObjectType::Node => {
                    let class = props.and_then(|p| p.get("media.class")).unwrap_or_default().to_string();
                    if !interesting(&class) {
                        return;
                    }
                    let Ok(node) = registry.bind::<Node, _>(global) else { return };
                    let (info_graph, param_graph) = (Rc::downgrade(&bind_graph), Rc::downgrade(&bind_graph));
                    let listener = node
                        .add_listener_local()
                        .info(move |info| {
                            let Some(graph) = info_graph.upgrade() else { return };
                            let mut graph = graph.borrow_mut();
                            let Some(entry) = graph.nodes.get_mut(&info.id()) else { return };
                            entry.running = matches!(info.state(), NodeState::Running);
                            // props come with the first info and when they change; keep
                            // what is known when an event leaves a key out
                            if let Some(props) = info.props().filter(|_| info.change_mask().contains(pw::node::NodeChangeMask::PROPS)) {
                                let get = |k: &str| props.get(k).map(String::from);
                                let set = |field: &mut String, value: Option<String>| {
                                    if let Some(value) = value {
                                        *field = value;
                                    }
                                };
                                set(&mut entry.name, get("node.name"));
                                set(&mut entry.description, get("node.description").or_else(|| get("node.nick")));
                                set(&mut entry.app, get("application.name"));
                                set(&mut entry.title, get("media.name"));
                                entry.serial = get("object.serial").or(entry.serial.take());
                                entry.device = get("device.id").and_then(|v| v.parse().ok()).or(entry.device);
                                entry.card_device = get("card.profile.device").and_then(|v| v.parse().ok()).or(entry.card_device);
                            }
                            graph.dirty = true;
                        })
                        .param(move |_seq, kind, _index, _next, param| {
                            let (Some(graph), Some(param)) = (param_graph.upgrade(), param) else { return };
                            if kind != ParamType::Props {
                                return;
                            }
                            let Some(object) = deserialize(param) else { return };
                            let (volumes, mute) = read_props(&object);
                            let mut graph = graph.borrow_mut();
                            if let Some(entry) = graph.nodes.get_mut(&id) {
                                if let Some(volumes) = volumes {
                                    entry.volumes = volumes;
                                }
                                if let Some(mute) = mute {
                                    entry.muted = mute;
                                }
                                graph.dirty = true;
                            }
                        })
                        .register();
                    node.subscribe_params(&[ParamType::Props]);
                    let entry = NodeEntry {
                        proxy: Rc::new(node),
                        _listener: listener,
                        class,
                        name: String::new(),
                        description: String::new(),
                        app: String::new(),
                        title: String::new(),
                        serial: None,
                        device: None,
                        card_device: None,
                        volumes: Vec::new(),
                        muted: false,
                        running: false,
                    };
                    let mut graph = bind_graph.borrow_mut();
                    graph.nodes.insert(id, entry);
                    graph.dirty = true;
                }
                ObjectType::Device => {
                    if props.and_then(|p| p.get("media.class")) != Some("Audio/Device") {
                        return;
                    }
                    let Ok(device) = registry.bind::<Device, _>(global) else { return };
                    let routes_graph = Rc::downgrade(&bind_graph);
                    let listener = device
                        .add_listener_local()
                        .param(move |_seq, kind, index, _next, param| {
                            let (Some(graph), Some(param)) = (routes_graph.upgrade(), param) else { return };
                            if kind != ParamType::Route {
                                return;
                            }
                            let Some(object) = deserialize(param) else { return };
                            let (mut route_index, mut route_device, mut volumes, mut mute) = (None, None, None, None);
                            for prop in &object.properties {
                                match (prop.key, &prop.value) {
                                    (spa::SPA_PARAM_ROUTE_index, Value::Int(i)) => route_index = Some(*i),
                                    (spa::SPA_PARAM_ROUTE_device, Value::Int(d)) => route_device = Some(*d),
                                    (spa::SPA_PARAM_ROUTE_props, Value::Object(props)) => (volumes, mute) = read_props(props),
                                    _ => {}
                                }
                            }
                            let mut graph = graph.borrow_mut();
                            if let (Some(entry), Some(index_), Some(device)) = (graph.devices.get_mut(&id), route_index, route_device) {
                                // the first param of an enumeration replaces the list
                                if index == 0 {
                                    entry.routes.clear();
                                }
                                entry.routes.retain(|r| r.device != device);
                                entry.routes.push(Route { index: index_, device, volumes, mute });
                                graph.dirty = true;
                            }
                        })
                        .register();
                    device.subscribe_params(&[ParamType::Route]);
                    bind_graph.borrow_mut().devices.insert(id, DeviceEntry { proxy: Rc::new(device), _listener: listener, routes: Vec::new() });
                }
                ObjectType::Link => {
                    let Ok(link) = registry.bind::<Link, _>(global) else { return };
                    let link_graph = Rc::downgrade(&bind_graph);
                    let listener = link
                        .add_listener_local()
                        .info(move |info| {
                            let Some(graph) = link_graph.upgrade() else { return };
                            let mut graph = graph.borrow_mut();
                            if let Some(entry) = graph.links.get_mut(&info.id()) {
                                entry.0 = info.output_node_id();
                                entry.1 = info.input_node_id();
                                graph.dirty = true;
                            }
                        })
                        .register();
                    bind_graph.borrow_mut().links.insert(id, (0, 0, link, listener));
                }
                ObjectType::Metadata => {
                    if props.and_then(|p| p.get("metadata.name")) != Some("default") {
                        return;
                    }
                    let Ok(metadata) = registry.bind::<Metadata, _>(global) else { return };
                    let meta_graph = Rc::downgrade(&bind_graph);
                    let listener = metadata
                        .add_listener_local()
                        .property(move |subject, key, _type, value| {
                            let Some(graph) = meta_graph.upgrade() else { return 0 };
                            if subject != 0 {
                                return 0;
                            }
                            let mut graph = graph.borrow_mut();
                            let name = value.and_then(json_name);
                            match key {
                                Some("default.audio.sink") => graph.default_sink = name,
                                Some("default.audio.source") => graph.default_source = name,
                                None => {
                                    graph.default_sink = None;
                                    graph.default_source = None;
                                }
                                _ => return 0,
                            }
                            graph.dirty = true;
                            0
                        })
                        .register();
                    bind_graph.borrow_mut().default_metadata = Some((Rc::new(metadata), listener));
                }
                _ => {}
            }
        })
        .global_remove({
            let graph = graph.clone();
            move |id| {
                let mut graph = graph.borrow_mut();
                let removed = graph.nodes.remove(&id).is_some() | graph.links.remove(&id).is_some() | graph.devices.remove(&id).is_some();
                if removed {
                    graph.dirty = true;
                }
            }
        })
        .register();

    // actions from the shell
    let action_graph = graph.clone();
    let receiver = rx.attach(main_loop.loop_(), move |action| {
        // the graph is not borrowed while the change runs, see `Op`
        let op = action_graph.borrow().act(action);
        match op {
            Ok(op) => op.run(),
            Err(e) => crate::core::log::warn!("audio: {e}"),
        }
    });

    // publish changes, batched
    let publish_graph = graph.clone();
    let publish_shared = shared.clone();
    let timer = main_loop.loop_().add_timer(move |_| {
        let mut graph = publish_graph.borrow_mut();
        if std::mem::take(&mut graph.dirty) {
            publish_shared.lock().audio = graph.snapshot();
        }
    });
    let interval = Some(Duration::from_millis(50));
    timer.update_timer(interval, interval).into_result().map_err(|e| e.to_string())?;

    main_loop.run();
    drop(timer);
    Ok(receiver.deattach())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_curve() {
        for v in [0.0, 0.3, 1.0, 1.4] {
            assert!((perceived(linear(v)) - v).abs() < 1e-5);
        }
        assert_eq!(linear(0.5), 0.125);
        assert_eq!(perceived(-1.0), 0.0);
    }

    #[test]
    fn default_metadata_names() {
        assert_eq!(json_name(r#"{"name":"alsa_output.x"}"#).as_deref(), Some("alsa_output.x"));
        assert_eq!(json_name("nope"), None);
    }

    #[test]
    fn props_pods_round_trip() {
        let value = Value::Object(Object {
            type_: spa::SPA_TYPE_OBJECT_Props,
            id: spa::SPA_PARAM_Props,
            properties: vec![
                Property { key: spa::SPA_PROP_channelVolumes, flags: PropertyFlags::empty(), value: Value::ValueArray(ValueArray::Float(vec![0.5, 0.25])) },
                Property { key: spa::SPA_PROP_mute, flags: PropertyFlags::empty(), value: Value::Bool(true) },
            ],
        });
        let bytes = serialize(&value).unwrap();
        let object = deserialize(Pod::from_bytes(&bytes).unwrap()).unwrap();
        assert_eq!(read_props(&object), (Some(vec![0.5, 0.25]), Some(true)));
    }
}

/// Changes the real default sink's volume by 1% and back:
/// `cargo test sets_the_real_volume -- --ignored --nocapture`.
#[cfg(test)]
#[test]
#[ignore = "changes the volume of the running PipeWire"]
fn sets_the_real_volume() {
    let shared = Shared::default();
    let handle = start(shared.clone());
    let read = || shared.lock().audio.default_sink().map(|s| s.volume);
    let wait = |what: &str, ok: &dyn Fn() -> bool| {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !ok() {
            assert!(std::time::Instant::now() < deadline, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    wait("the default sink", &|| read().is_some());
    let before = read().unwrap();
    println!("default sink at {before:.3}");
    handle.act(AudioAction::SetVolume(Target::DefaultSink, before + 0.01)).unwrap();
    wait("the new volume", &|| read().is_some_and(|v| (v - (before + 0.01)).abs() < 0.002));
    println!("set to {:.3}", read().unwrap());
    handle.act(AudioAction::SetVolume(Target::DefaultSink, before)).unwrap();
    wait("the old volume", &|| read().is_some_and(|v| (v - before).abs() < 0.002));
    println!("restored {:.3}", read().unwrap());
}

