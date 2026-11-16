//! Traits implemented by the generated CDP bindings.

use serde::{Serialize, de::DeserializeOwned};

/// A CDP command: its parameters serialize to the request `params`, and
/// `Returns` deserializes from the response `result`.
pub trait Command: Serialize {
    type Returns: DeserializeOwned;
    /// Fully qualified wire method, e.g. `"Page.navigate"`.
    const METHOD: &'static str;
}

/// A CDP event payload.
pub trait Event: DeserializeOwned {
    /// Fully qualified wire method, e.g. `"Page.loadEventFired"`.
    const METHOD: &'static str;
}
