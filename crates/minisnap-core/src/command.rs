/// Result of running an external command.
#[derive(Debug, Clone)]
pub struct CommandOutput {
    /// Whether the command exited successfully.
    pub success: bool,
    /// Process exit code, when the process exited normally.
    pub exit_code: Option<i32>,
    /// Captured standard error.
    pub stderr: String,
}

/// Runs one external command.
pub trait CommandRunner: Send + Sync {
    /// Run `program` with `args` and report its result.
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, std::io::Error>;
}

/// Runs commands through the operating system.
pub struct SystemCommandRunner;

impl CommandRunner for SystemCommandRunner {
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, std::io::Error> {
        let output = std::process::Command::new(program).args(args).output()?;
        Ok(CommandOutput {
            success: output.status.success(),
            exit_code: output.status.code(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}
