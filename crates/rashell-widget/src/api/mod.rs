//! The shell's API: state widgets can read ([`Topic`]s) and [`Action`]s they
//! can perform.
//!
//! State is pushed by the shell, only for the topics a widget subscribed to
//! ([`Ctx::subscribe`](crate::Ctx::subscribe)) and only when it changed.
//! Actions are requests answered by the shell
//! ([`Ctx::act`](crate::Ctx::act)).
//!
//! The API is versioned with [`API_VERSION`]. Within a version, topics,
//! actions and fields are only added, never changed or removed.

pub mod audio;
pub mod bluetooth;
pub mod calendar;
pub mod clipboard;
pub mod compositor;
pub mod hardware;
pub mod media;
pub mod network;
pub mod notifications;
pub mod outputs;
pub mod shell;
pub mod tray;

use serde::{Deserialize, Serialize};

pub use audio::{Audio, AudioAction, Spectrum};
pub use bluetooth::{Bluetooth, BluetoothAction};
pub use calendar::Calendar;
pub use clipboard::{Clipboard, ClipboardAction};
pub use compositor::{Compositor, CompositorAction, Window, Workspace};
pub use hardware::{Brightness, BrightnessAction, Keyboard, Power, PowerAction};
pub use media::{Media, MediaAction};
pub use network::{Network, NetworkAction};
pub use notifications::{NotificationAction, Notifications};
pub use outputs::{Output, Outputs};
pub use shell::{PaletteInfo, Session, Shell, ShellAction, ThemeChoice};
pub use tray::{Tray, TrayAction};

/// Major version of the API. The shell refuses widgets built for another one.
pub const API_VERSION: u32 = 1;

/// The kinds of state a widget can subscribe to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum TopicKind {
    Compositor,
    Outputs,
    Shell,
    Audio,
    Network,
    /// [`Network`] with wifi scanning: subscribe while showing networks.
    NetworkScan,
    Bluetooth,
    /// [`Bluetooth`] with discovery: subscribe while showing devices nearby.
    BluetoothScan,
    Media,
    Clipboard,
    Notifications,
    Tray,
    Keyboard,
    Power,
    Brightness,
    Spectrum,
    Calendar,
}

/// A new value of a topic.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum StateUpdate {
    Compositor(Compositor),
    Outputs(Outputs),
    Shell(Shell),
    Audio(Audio),
    Network(Network),
    Bluetooth(Bluetooth),
    Media(Media),
    Clipboard(Clipboard),
    Notifications(Notifications),
    Tray(Tray),
    Keyboard(Keyboard),
    Power(Power),
    Brightness(Brightness),
    Spectrum(Spectrum),
    Calendar(Calendar),
}

impl StateUpdate {
    pub fn kind(&self) -> TopicKind {
        match self {
            Self::Compositor(_) => TopicKind::Compositor,
            Self::Outputs(_) => TopicKind::Outputs,
            Self::Shell(_) => TopicKind::Shell,
            Self::Audio(_) => TopicKind::Audio,
            Self::Network(_) => TopicKind::Network,
            Self::Bluetooth(_) => TopicKind::Bluetooth,
            Self::Media(_) => TopicKind::Media,
            Self::Clipboard(_) => TopicKind::Clipboard,
            Self::Notifications(_) => TopicKind::Notifications,
            Self::Tray(_) => TopicKind::Tray,
            Self::Keyboard(_) => TopicKind::Keyboard,
            Self::Power(_) => TopicKind::Power,
            Self::Brightness(_) => TopicKind::Brightness,
            Self::Spectrum(_) => TopicKind::Spectrum,
            Self::Calendar(_) => TopicKind::Calendar,
        }
    }
}

/// A type of state a widget can subscribe to.
pub trait Topic: Sized + 'static {
    const KIND: TopicKind;
    fn from_update(update: &StateUpdate) -> Option<&Self>;
}

macro_rules! topic {
    ($ty:ty, $variant:ident) => {
        impl Topic for $ty {
            const KIND: TopicKind = TopicKind::$variant;
            fn from_update(update: &StateUpdate) -> Option<&Self> {
                match update {
                    StateUpdate::$variant(value) => Some(value),
                    #[allow(unreachable_patterns)]
                    _ => None,
                }
            }
        }
    };
}
topic!(Compositor, Compositor);
topic!(Outputs, Outputs);
topic!(Shell, Shell);
topic!(Audio, Audio);
topic!(Network, Network);
topic!(Bluetooth, Bluetooth);
topic!(Media, Media);
topic!(Clipboard, Clipboard);
topic!(Notifications, Notifications);
topic!(Tray, Tray);
topic!(Keyboard, Keyboard);
topic!(Power, Power);
topic!(Brightness, Brightness);
topic!(Spectrum, Spectrum);
topic!(Calendar, Calendar);

/// Subscribing to this gives the [`Network`] topic with wifi scanning on.
pub struct NetworkScan;

impl Topic for NetworkScan {
    const KIND: TopicKind = TopicKind::NetworkScan;
    fn from_update(_: &StateUpdate) -> Option<&Self> {
        None
    }
}

/// Subscribing to this gives the [`Bluetooth`] topic with discovery on.
pub struct BluetoothScan;

impl Topic for BluetoothScan {
    const KIND: TopicKind = TopicKind::BluetoothScan;
    fn from_update(_: &StateUpdate) -> Option<&Self> {
        None
    }
}

/// Something a widget asks the shell to do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Action {
    Compositor(CompositorAction),
    Shell(ShellAction),
    Audio(AudioAction),
    Network(NetworkAction),
    Bluetooth(BluetoothAction),
    Media(MediaAction),
    Clipboard(ClipboardAction),
    Notifications(NotificationAction),
    Tray(TrayAction),
    Power(PowerAction),
    Brightness(BrightnessAction),
}

macro_rules! action {
    ($ty:ty, $variant:ident) => {
        impl From<$ty> for Action {
            fn from(action: $ty) -> Self {
                Self::$variant(action)
            }
        }
    };
}
action!(CompositorAction, Compositor);
action!(ShellAction, Shell);
action!(AudioAction, Audio);
action!(NetworkAction, Network);
action!(BluetoothAction, Bluetooth);
action!(MediaAction, Media);
action!(ClipboardAction, Clipboard);
action!(NotificationAction, Notifications);
action!(TrayAction, Tray);
action!(PowerAction, Power);
action!(BrightnessAction, Brightness);

/// The shell's answer to an [`Action`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Reply {
    Done,
    /// A message to show, e.g. the result of connecting to a network.
    Message(String),
    /// A tray item's menu.
    Menu(Vec<tray::MenuEntry>),
}
