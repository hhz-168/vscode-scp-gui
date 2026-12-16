use crate::map_err;
use bollard::container::LogOutput;
use bollard::exec::{CreateExecOptions, StartExecOptions, StartExecResults};
use bollard::Docker;
use futures::StreamExt;
use scpgui_core::error::{Error, ErrorCode, Result};

#[derive(Debug, Default)]
pub struct ExecOutput {
    pub code: i64,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl ExecOutput {
    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
    pub fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

fn missing_tool(cmd0: &str) -> Error {
    Error::new(
        ErrorCode::Unsupported,
        format!("This container has no `{cmd0}` command, so folders cannot be listed/changed here (file transfer by path still works)"),
    )
}

/// Run `cmd` (argv, no shell) inside the container and collect its output.
pub async fn run(
    docker: &Docker,
    container: &str,
    user: Option<&str>,
    cmd: &[&str],
) -> Result<ExecOutput> {
    let cmd0 = cmd.first().copied().unwrap_or("");
    let cfg = CreateExecOptions::<String> {
        attach_stdout: Some(true),
        attach_stderr: Some(true),
        cmd: Some(cmd.iter().map(|s| s.to_string()).collect()),
        user: user.map(str::to_string),
        ..Default::default()
    };
    let created = docker
        .create_exec(container, cfg)
        .await
        .map_err(|e| map_err(e, ""))?;
    let started = docker
        .start_exec(
            &created.id,
            Some(StartExecOptions {
                detach: false,
                tty: false,
                output_capacity: None,
            }),
        )
        .await
        .map_err(|e| {
            let s = e.to_string();
            if s.contains("executable file not found") || s.contains("no such file or directory") {
                missing_tool(cmd0)
            } else {
                map_err(e, "")
            }
        })?;

    let mut out = ExecOutput::default();
    match started {
        StartExecResults::Attached { mut output, input } => {
            drop(input);
            while let Some(chunk) = output.next().await {
                match chunk.map_err(|e| map_err(e, ""))? {
                    LogOutput::StdOut { message } | LogOutput::Console { message } => {
                        out.stdout.extend_from_slice(&message)
                    }
                    LogOutput::StdErr { message } => out.stderr.extend_from_slice(&message),
                    LogOutput::StdIn { .. } => {}
                }
            }
        }
        StartExecResults::Detached => {}
    }
    let info = docker
        .inspect_exec(&created.id)
        .await
        .map_err(|e| map_err(e, ""))?;
    out.code = info.exit_code.unwrap_or(-1);

    let err_text = out.stderr_text();
    if (out.code == 126 || out.code == 127)
        && (err_text.contains("not found")
            || err_text.contains("executable")
            || err_text.is_empty())
    {
        return Err(missing_tool(cmd0));
    }
    Ok(out)
}
