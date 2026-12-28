//! Asks others, with HTTP and with WebSockets. Apart from [`net_server`](crate::net_server), because a script can be allowed only one of them.

pub use crate::net::{
    client::{Answer, is_file, request},
    websocket::{close, connect, is_closed, next_event, send, wait_for_connection},
};
