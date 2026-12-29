//! Answers others, with HTTP and with WebSockets.

pub use crate::net::server::{
    answer_later, close, close_socket, is_socket_closed, listen, next_event, request, respond,
    send, upgrade, waited,
};
