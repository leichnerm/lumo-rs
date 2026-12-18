//! Shared control surface for local smart-home adapters.
use tokio::sync::watch;

/// Levels use Lumo's native 0..=1 scale. Processing is the requested power
/// state and stays on during temporary signal loss.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub processing: bool,
    pub brightness: f64,
    pub dynamics: f64,
    pub immersion: f64,
}

#[derive(Clone, Copy, Debug)]
pub enum Command {
    Processing(bool),
    Brightness(f64),
    Dynamics(f64),
    Immersion(f64),
}

/// Give each adapter a clone. Read the initial value with borrow_and_update,
/// then await changed. Copy values before awaiting or sending commands.
pub trait Controls: Clone + Send + Sync + 'static {
    fn subscribe(&self) -> watch::Receiver<State>;
    fn apply(&self, command: Command) -> impl Future<Output = anyhow::Result<State>> + Send;
}
