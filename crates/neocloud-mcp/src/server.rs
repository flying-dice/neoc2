//! Connects the tools to an MCP client.

use std::sync::Arc;

use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    handler::server::common::reject_cursor,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
        ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig,
    },
    service::{QuitReason, RequestContext, ServerInitializeError},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    task::spawn_blocking,
};

use crate::{
    operation::{Api, NotCalled, Operation},
    tools,
};

struct Server<A> {
    api: Arc<A>,
}

/// Returns once the client has closed the connection.
pub async fn serve<A, R, W>(api: A, connection: (R, W)) -> Result<(), String>
where
    A: Api,
    R: AsyncRead + Send + Unpin + 'static,
    W: AsyncWrite + Send + Unpin + 'static,
{
    let server = Server { api: Arc::new(api) };
    // The texts of these errors can have the message of the client in them.
    let running = match server.serve(connection).await {
        Ok(running) => running,
        Err(ServerInitializeError::ConnectionClosed(_)) => return Ok(()),
        Err(_) => return Err("the MCP client did not start a valid session".to_owned()),
    };
    match running.waiting().await {
        Ok(QuitReason::JoinError(_)) | Err(_) => Err("the MCP session broke off".to_owned()),
        Ok(_) => Ok(()),
    }
}

impl<A: Api> ServerHandler for Server<A> {
    fn get_info(&self) -> ServerConfig {
        let version = env!("CARGO_PKG_VERSION");
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("neocloud", version))
            .with_instructions(tools::INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        reject_cursor(request.as_ref())?;
        Ok(ListToolsResult::with_all_items(tools::all()))
    }

    /// A change goes on if the client cancels the call, as the server would finish it anyway.
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let arguments = request.arguments.unwrap_or_default();
        let operation = match Operation::parse(&request.name, arguments) {
            Ok(operation) => operation,
            Err(NotCalled::UnknownTool) => {
                return Err(ErrorData::invalid_params("there is no such tool", None));
            }
            Err(NotCalled::Invalid(problem)) => return Ok(failed(problem)),
        };
        let api = Arc::clone(&self.api);
        let outcome = spawn_blocking(move || operation.perform(&*api)).await;
        Ok(match outcome {
            Ok(Ok(answer)) => {
                CallToolResult::success(vec![ContentBlock::text(answer.to_string())]).into()
            }
            Ok(Err(problem)) => failed(problem),
            Err(_) => failed(
                "The MCP server failed. If this was a change, it may have been made: look at get_app before anything else."
                    .to_owned(),
            ),
        })
    }
}

fn failed(problem: String) -> CallToolResponse {
    CallToolResult::error(vec![ContentBlock::text(problem)]).into()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::{Value, json};
    use tokio::{
        io::{duplex, split},
        time::timeout,
    };

    use super::*;
    use crate::operation::tests::Fake;

    const TOOLS: [&str; 8] = [
        "platform_info",
        "list_apps",
        "get_app",
        "list_revisions",
        "get_revision",
        "read_logs",
        "deploy_app",
        "rollback_app",
    ];

    fn request(tool: &'static str, arguments: Value) -> CallToolRequestParams {
        let arguments = arguments.as_object().unwrap().clone();
        CallToolRequestParams::new(tool).with_arguments(arguments)
    }

    fn text(result: &CallToolResult) -> &str {
        &result.content[0].as_text().unwrap().text
    }

    #[tokio::test]
    async fn a_client_lists_and_calls_tools_until_it_closes_the_connection() {
        let (near, far) = duplex(64 << 10);
        let apps = json!({ "apps": [] });
        let fake = Fake::new([Ok((200, apps.clone())), Ok((404, Value::Null))]);
        let serving = tokio::spawn(serve(fake, split(far)));
        let client = ().serve(near).await.unwrap();

        let tools = client.list_all_tools().await.unwrap();
        let names = tools.iter().map(|tool| tool.name.as_ref());
        assert_eq!(names.collect::<Vec<_>>(), TOOLS);

        let result = client.call_tool(request("list_apps", json!({}))).await;
        let result = result.unwrap();
        assert_eq!(result.is_error, Some(false));
        assert_eq!(serde_json::from_str::<Value>(text(&result)).unwrap(), apps);

        let missing = request("get_app", json!({ "name": "shop" }));
        let result = client.call_tool(missing).await.unwrap();
        assert_eq!(result.is_error, Some(true));
        assert!(text(&result).starts_with("HTTP 404: "));

        // The fake has no more answers, so this would fail if there was a request.
        let invalid = request("get_app", json!({ "name": "../health" }));
        let result = client.call_tool(invalid).await.unwrap();
        assert_eq!(result.is_error, Some(true));
        assert!(text(&result).starts_with("`name`"));

        let unknown = request("delete_app", json!({ "name": "shop" }));
        assert!(client.call_tool(unknown).await.is_err());

        client.cancel().await.unwrap();
        let ended = timeout(Duration::from_secs(10), serving).await;
        assert_eq!(ended.expect("it does not end").unwrap(), Ok(()));
    }

    #[tokio::test]
    async fn a_connection_that_ends_before_a_session_is_no_error() {
        let (near, far) = duplex(1024);
        drop(near);
        let ended = timeout(Duration::from_secs(10), serve(Fake::new([]), split(far))).await;
        assert_eq!(ended.expect("it does not end"), Ok(()));
    }

    #[test]
    fn each_tool_says_what_it_takes_and_whether_it_changes_something() {
        for tool in tools::all() {
            let schema = tool.schema_as_json_value();
            assert_eq!(schema["additionalProperties"], false, "{}", tool.name);
            let changes = matches!(tool.name.as_ref(), "deploy_app" | "rollback_app");
            let hints = tool.annotations.unwrap();
            assert_eq!(hints.read_only_hint, Some(!changes), "{}", tool.name);
            assert_eq!(hints.destructive_hint, Some(changes), "{}", tool.name);
        }
    }
}
