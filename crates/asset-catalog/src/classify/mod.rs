//! Classification runs (§19.4): rules mode, the LLM batch job, audits and the review queue.
//! Owner: WP-53 (`mod`, `rules_run`, `audit`, `queue`), WP-54 (`llm`). Only the lead adds or
//! removes submodules here.

pub mod audit;
pub mod llm;
pub mod queue;
pub mod rules_run;
