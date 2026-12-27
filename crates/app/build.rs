//! Turns the Slint files into Rust code.

use slint_build::{CompileError, CompilerConfiguration, EmbedResourcesKind};

fn main() -> Result<(), CompileError> {
    let config = CompilerConfiguration::new()
        .with_edition((1, 19))
        // Only for the few parts that come with Slint. Everything else has its own colours.
        .with_style("fluent-dark".into())
        .embed_resources(EmbedResourcesKind::EmbedFiles);
    slint_build::compile_with_config("ui/window.slint", config)
}
