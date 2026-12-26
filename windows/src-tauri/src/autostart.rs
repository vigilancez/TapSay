//! Auto-start via a Task Scheduler task running with highest privileges.
//!
//! Using a scheduled task instead of the Run key means TapSay comes up elevated at
//! logon without a UAC prompt, which it needs in order to type into elevated windows.

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

const TASK_NAME: &str = "TapSay";
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// Don't flash a console window for schtasks / reg.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn schtasks(args: &[&str]) -> std::io::Result<std::process::Output> {
    Command::new("schtasks")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output()
}

fn reg_cmd(args: &[&str]) -> std::io::Result<std::process::Output> {
    Command::new("reg")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output()
}

fn is_task_enabled() -> bool {
    schtasks(&["/Query", "/TN", TASK_NAME])
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn is_run_key_enabled() -> bool {
    reg_cmd(&["query", RUN_KEY, "/v", TASK_NAME])
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn is_enabled() -> bool {
    is_task_enabled() || is_run_key_enabled()
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn task_xml(exe: &str, user: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>TapSay 语音输入（开机自启，最高权限）</Description>
    <URI>\{task}</URI>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <Delay>PT10S</Delay>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>false</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
    </Exec>
  </Actions>
</Task>
"#,
        task = TASK_NAME,
        user = xml_escape(user),
        exe = xml_escape(exe),
    )
}

fn current_user() -> String {
    let domain = std::env::var("USERDOMAIN").unwrap_or_default();
    let user = std::env::var("USERNAME").unwrap_or_default();
    if domain.is_empty() {
        user
    } else {
        format!("{domain}\\{user}")
    }
}

pub fn set(enabled: bool) -> anyhow::Result<()> {
    if enabled {
        let exe = std::env::current_exe()?;
        let exe = exe.to_string_lossy().to_string();
        if crate::winx::is_admin() {
            let _ = reg_cmd(&["delete", RUN_KEY, "/v", TASK_NAME, "/f"]);
            let xml = task_xml(&exe, &current_user());
            let path = crate::config::data_dir().join("autostart-task.xml");
            // schtasks expects the task file in UTF-16 with a BOM.
            let mut bytes = vec![0xFF, 0xFE];
            for unit in xml.encode_utf16() {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            std::fs::write(&path, bytes)?;
            let out = schtasks(&[
                "/Create",
                "/TN",
                TASK_NAME,
                "/XML",
                &path.to_string_lossy(),
                "/F",
            ])?;
            if !out.status.success() {
                anyhow::bail!(error_text(&out));
            }
            crate::log::info("autostart task created (elevated)");
        } else {
            let quoted = format!("\"{exe}\"");
            let out = reg_cmd(&[
                "add", RUN_KEY, "/v", TASK_NAME, "/t", "REG_SZ", "/d", &quoted, "/f",
            ])?;
            if !out.status.success() {
                anyhow::bail!(error_text(&out));
            }
            crate::log::info("autostart HKCU Run key created");
        }
    } else {
        let _ = reg_cmd(&["delete", RUN_KEY, "/v", TASK_NAME, "/f"]);
        if is_task_enabled() {
            let out = schtasks(&["/Delete", "/TN", TASK_NAME, "/F"])?;
            if !out.status.success() && is_task_enabled() {
                anyhow::bail!(error_text(&out));
            }
        }
        crate::log::info("autostart removed");
    }
    Ok(())
}

fn error_text(out: &std::process::Output) -> String {
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let text = format!("{stdout}{stderr}");
    let text = text.trim();
    if text.is_empty() {
        format!("schtasks 失败（退出码 {:?}）", out.status.code())
    } else {
        text.to_string()
    }
}
