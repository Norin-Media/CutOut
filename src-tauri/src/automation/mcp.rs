use super::jobs::{Jobs, Status};
use crate::automation_product::Request;
use rmcp::{
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    tool, tool_handler, tool_router, ErrorData, ServerHandler, ServiceExt,
};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
struct JobId {
    id: String,
}

#[derive(Clone)]
struct Server {
    jobs: Jobs,
    tool_router: ToolRouter<Self>,
}

fn reply(result: Result<Status, String>) -> Result<String, ErrorData> {
    result
        .map(|s| serde_json::to_string(&s).unwrap())
        .map_err(|e| ErrorData::invalid_params(e, None))
}
#[tool_router]
impl Server {
    #[tool(
        description = "Remove an image background and save a transparent PNG and return a job ID. Input and output paths are inside the configured workspace."
    )]
    async fn cutout_remove_background(
        &self,
        Parameters(request): Parameters<Request>,
    ) -> Result<String, ErrorData> {
        reply(self.jobs.start(request))
    }
    #[tool(
        description = "Get progress, the saved file path and byte counts, or the failure reason."
    )]
    async fn cutout_job_status(
        &self,
        Parameters(job): Parameters<JobId>,
    ) -> Result<String, ErrorData> {
        reply(self.jobs.get(&job.id, false))
    }
    #[tool(description = "Request cancellation of the specified job.")]
    async fn cutout_cancel_job(
        &self,
        Parameters(job): Parameters<JobId>,
    ) -> Result<String, ErrorData> {
        reply(self.jobs.get(&job.id, true))
    }
}
#[tool_handler(router = self.tool_router)]
impl ServerHandler for Server {}
pub async fn serve(jobs: Jobs) -> Result<(), String> {
    let server = Server {
        jobs,
        tool_router: Server::tool_router(),
    };
    let service = server
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|e| e.to_string())?;
    service.waiting().await.map_err(|e| e.to_string())?;
    Ok(())
}
