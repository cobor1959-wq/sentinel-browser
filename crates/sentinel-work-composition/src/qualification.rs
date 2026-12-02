//! Public-data retention only. Native and application composition stay identical.
use crate::{NativeWorkComposition, TrustedWorkRequest};
use sentinel_agent_controller::AgentWorkFailure;
use sentinel_app::PreparedAgentWork;

impl NativeWorkComposition {
    /// Explicit excluded public qualifier; never accepts private/BYOK task data.
    #[doc(hidden)]
    pub fn prepare_public_qualification(
        &self,
        request: TrustedWorkRequest,
    ) -> Result<PreparedAgentWork, AgentWorkFailure> {
        PreparedAgentWork::try_new_for_public_probe(
            request.input,
            request.config,
            request.access,
            request.task,
            self.ports(),
        )
    }
}
