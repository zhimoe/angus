#[tokio::main]
async fn main() {
    if let Err(e) = angus_core::mcp::mock_server::run_stdio().await {
        eprintln!("angus-mcp-mock: {e}");
        std::process::exit(1);
    }
}
