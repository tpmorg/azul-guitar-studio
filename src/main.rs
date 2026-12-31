//! The standalone app: the same plugin, in its own window.
//!
//! Input starts off, because a laptop's own microphone and speakers would
//! howl. Press Cmd+I in the window to turn the guitar on.

fn main() {
    truce_standalone::run::<vguitar::Plugin>();
}
