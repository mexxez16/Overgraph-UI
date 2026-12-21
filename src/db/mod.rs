//! DB layer (Plan Step 3): Facade with two access modes + GQL gate.
//! Transport: HTTP/JSON against the local Sidecar `overgraphd`.

pub mod client;
pub mod connect;
pub mod edit;
pub mod facade;
pub mod gql_gate;
pub mod session;

