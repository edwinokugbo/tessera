//! Plane B Structured-JSON Inference Client, UI DBlet Compiler & Semantic Error Interceptor.
//! Owned by Agent 2 (Plane B AI & Ecosystem).

pub mod compiler;
pub mod error_interceptor;
pub mod error_sink;
pub mod inference;
pub mod mock;
pub mod report;
pub mod theme_lint;

pub use compiler::DbletCompiler;
pub use error_interceptor::SemanticErrorInterceptor;
pub use error_sink::CompositeErrorSink;
pub use inference::HttpInferenceProvider;
pub use mock::{CompileCallRecord, MockInferenceProvider, SpyInferenceProvider};
pub use theme_lint::ThemeContractLinter;
