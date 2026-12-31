//! Running the Docker-based VPN proxy from a terminal window, for people who would rather
//! not paste a command themselves. The terminal stays visible so every step can be read and
//! answered; nothing here runs hidden.

use crate::error::{Error, Result};
use std::path::PathBuf;
use std::process::Command;

const CONTAINER: &str = "relay-inbox-vpn";
const IMAGE: &str = "qmcgaw/gluetun";

/// Places Docker installs itself that a desktop app's PATH often does not include.
fn extra_paths() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> =
        ["/usr/local/bin", "/opt/homebrew/bin", "/Applications/Docker.app/Contents/Resources/bin", "/snap/bin", "/usr/bin"].iter().map(PathBuf::from).collect();
    if let Ok(pf) = std::env::var("ProgramFiles") {
        dirs.push(PathBuf::from(pf).join("Docker").join("Docker").join("resources").join("bin"));
    }
    dirs
}

fn docker_path() -> Option<PathBuf> {
    let name = if cfg!(windows) { "docker.exe" } else { "docker" };
    let on_path = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default();
    on_path.into_iter().chain(extra_paths()).map(|dir| dir.join(name)).find(|p| p.is_file())
}

fn quiet(mut command: Command) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window flashing up behind the app.
        command.creation_flags(0x0800_0000);
    }
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    command
}

/// "missing" when Docker is not installed, "stopped" when it is installed but not running,
/// "ready" when it answers.
pub fn docker_status() -> &'static str {
    let Some(docker) = docker_path() else { return "missing" };
    let mut command = Command::new(docker);
    command.arg("info");
    match quiet(command).status() {
        Ok(status) if status.success() => "ready",
        _ => "stopped",
    }
}

/// Only plain NAME=value pairs go to the container: names are checked, and a value may not
/// contain a line break, so nothing typed into the form can add a setting of its own.
fn env_file(env: &[(String, String)]) -> Result<String> {
    let mut out = String::new();
    for (name, value) in env {
        let ok_name = !name.is_empty() && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if !ok_name || value.contains(['\n', '\r']) {
            return Err(Error::msg("One of the VPN details contains characters that cannot be used."));
        }
        out.push_str(&format!("{name}={value}\n"));
    }
    Ok(out)
}

#[cfg_attr(windows, allow(dead_code))]
fn unix_script(env_path: &str) -> String {
    format!(
        r#"#!/bin/bash
export PATH="$PATH:/usr/local/bin:/opt/homebrew/bin:/Applications/Docker.app/Contents/Resources/bin:/snap/bin"
ENVFILE='{env_path}'
trap 'rm -f "$ENVFILE" "$0"' EXIT
echo "Relay Inbox: setting up the VPN proxy"
echo "This starts one small container that holds the VPN connection. Nothing else on this computer is changed."
echo
if ! command -v docker >/dev/null 2>&1; then
  echo "Docker is not installed yet. It is the program that runs the container."
  if [ "$(uname)" = "Darwin" ]; then
    if command -v brew >/dev/null 2>&1; then
      read -r -p "Install Docker Desktop with Homebrew now? [y/N] " answer
      case "$answer" in y*|Y*) brew install --cask docker && open -a Docker ;; esac
    else
      echo "Opening the Docker Desktop download page. Install it, start it, then come back here."
      open "https://www.docker.com/products/docker-desktop/"
    fi
  else
    echo "Install it with your package manager, for example:  sudo apt install docker.io"
    echo "or see https://docs.docker.com/engine/install/"
  fi
  read -r -p "Press Enter once Docker is installed (Ctrl+C to stop)... " _
  if ! command -v docker >/dev/null 2>&1; then
    echo "Docker still cannot be found. Close this window, finish installing it, and press the button in Relay Inbox again."
    read -r -p "Press Enter to close. " _
    exit 1
  fi
fi
until docker info >/dev/null 2>&1; do
  read -r -p "Docker is installed but not running. Start it, wait until it says it is running, then press Enter... " _ || exit 1
done
echo "Starting the VPN container (the first time this downloads about 40 MB)..."
docker rm -f {CONTAINER} >/dev/null 2>&1
if ! docker run -d --name {CONTAINER} --restart unless-stopped --cap-add=NET_ADMIN --device /dev/net/tun --env-file "$ENVFILE" -e HTTPPROXY=on -p 127.0.0.1:8888:8888 {IMAGE}; then
  echo
  echo "Docker could not start the container. The message above says why."
  read -r -p "Press Enter to close. " _
  exit 1
fi
echo "Waiting for the VPN to connect..."
for _ in $(seq 1 30); do
  seen=$(curl -s -m 5 -x http://127.0.0.1:8888 https://www.cloudflare.com/cdn-cgi/trace 2>/dev/null | grep '^ip=')
  [ -n "$seen" ] && break
  sleep 2
done
echo
if [ -n "$seen" ]; then
  echo "Connected. Through the VPN the outside world sees: ${{seen#ip=}}"
  echo "Back in Relay Inbox, press \"Use this proxy\"."
else
  echo "The VPN did not come up. The last lines from the container:"
  docker logs --tail 15 {CONTAINER} 2>&1
  echo
  echo "A wrong username or password is the usual cause."
fi
read -r -p "Press Enter to close. " _
"#
    )
}

#[cfg_attr(not(windows), allow(dead_code))]
fn windows_script(env_path: &str) -> String {
    format!(
        r#"$ErrorActionPreference = 'Continue'
$envFile = '{env_path}'
$docker = "$env:ProgramFiles\Docker\Docker\resources\bin"
if (Test-Path $docker) {{ $env:Path = "$env:Path;$docker" }}
Write-Host 'Relay Inbox: setting up the VPN proxy'
Write-Host 'This starts one small container that holds the VPN connection. Nothing else on this computer is changed.'
Write-Host ''
try {{
  if (-not (Get-Command docker -ErrorAction SilentlyContinue)) {{
    Write-Host 'Docker is not installed yet. It is the program that runs the container.'
    if (Get-Command winget -ErrorAction SilentlyContinue) {{
      $answer = Read-Host 'Install Docker Desktop now? Windows will ask for permission, and may need a restart [y/N]'
      if ($answer -match '^[yY]') {{ winget install -e --id Docker.DockerDesktop }}
    }} else {{
      Write-Host 'Opening the Docker Desktop download page. Install it, start it, then come back here.'
      Start-Process 'https://www.docker.com/products/docker-desktop/'
    }}
    Read-Host 'Press Enter once Docker Desktop is installed and started (close this window to stop)' | Out-Null
    if (Test-Path $docker) {{ $env:Path = "$env:Path;$docker" }}
    if (-not (Get-Command docker -ErrorAction SilentlyContinue)) {{
      Write-Host 'Docker still cannot be found. If the installer asked for a restart, restart, start Docker Desktop, and press the button in Relay Inbox again.'
      return
    }}
  }}
  while ($true) {{
    docker info *> $null
    if ($LASTEXITCODE -eq 0) {{ break }}
    Read-Host 'Docker is installed but not running. Start Docker Desktop, wait until it says it is running, then press Enter' | Out-Null
  }}
  Write-Host 'Starting the VPN container (the first time this downloads about 40 MB)...'
  docker rm -f {CONTAINER} *> $null
  docker run -d --name {CONTAINER} --restart unless-stopped --cap-add=NET_ADMIN --device /dev/net/tun --env-file "$envFile" -e HTTPPROXY=on -p 127.0.0.1:8888:8888 {IMAGE}
  if ($LASTEXITCODE -ne 0) {{
    Write-Host ''
    Write-Host 'Docker could not start the container. The message above says why.'
    return
  }}
  Write-Host 'Waiting for the VPN to connect...'
  $seen = $null
  foreach ($i in 1..30) {{
    $seen = (curl.exe -s -m 5 -x http://127.0.0.1:8888 https://www.cloudflare.com/cdn-cgi/trace 2>$null | Select-String '^ip=' | Select-Object -First 1)
    if ($seen) {{ break }}
    Start-Sleep -Seconds 2
  }}
  Write-Host ''
  if ($seen) {{
    Write-Host ('Connected. Through the VPN the outside world sees: ' + ($seen.Line -replace '^ip=', ''))
    Write-Host 'Back in Relay Inbox, press "Use this proxy".'
  }} else {{
    Write-Host 'The VPN did not come up. The last lines from the container:'
    docker logs --tail 15 {CONTAINER}
    Write-Host ''
    Write-Host 'A wrong username or password is the usual cause.'
  }}
}} finally {{
  Remove-Item -Force -ErrorAction SilentlyContinue $envFile
  Remove-Item -Force -ErrorAction SilentlyContinue $PSCommandPath
  Read-Host 'Press Enter to close' | Out-Null
}}
"#
    )
}

/// Write the settings and the script to a private folder, then open them in a terminal.
pub fn run_vpn_container(env: &[(String, String)]) -> Result<()> {
    let dir = std::env::temp_dir().join("RelayInbox-vpn");
    std::fs::create_dir_all(&dir)?;
    let env_path = dir.join("vpn.env");
    std::fs::write(&env_path, env_file(env)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        let _ = std::fs::set_permissions(&env_path, std::fs::Permissions::from_mode(0o600));
    }
    let env_text = env_path.to_string_lossy().into_owned();
    if env_text.contains('\'') {
        let _ = std::fs::remove_file(&env_path);
        return Err(Error::msg("The temporary folder has a name the script cannot use."));
    }
    let opened = open_terminal(&dir, &env_text);
    if opened.is_err() {
        let _ = std::fs::remove_file(&env_path);
    }
    opened
}

#[cfg(windows)]
fn open_terminal(dir: &std::path::Path, env_path: &str) -> Result<()> {
    let script = dir.join("start-vpn.ps1");
    std::fs::write(&script, windows_script(env_path))?;
    Command::new("cmd")
        .args(["/C", "start", "Relay Inbox VPN", "powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .spawn()
        .map(|_| ())
        .map_err(|e| Error::msg(format!("A terminal window could not be opened: {e}")))
}

#[cfg(target_os = "macos")]
fn open_terminal(dir: &std::path::Path, env_path: &str) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    // Terminal runs any file ending in .command when it is opened.
    let script = dir.join("start-vpn.command");
    std::fs::write(&script, unix_script(env_path))?;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))?;
    Command::new("open").arg(&script).spawn().map(|_| ()).map_err(|e| Error::msg(format!("Terminal could not be opened: {e}")))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn open_terminal(dir: &std::path::Path, env_path: &str) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("start-vpn.sh");
    std::fs::write(&script, unix_script(env_path))?;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))?;
    let path = script.to_string_lossy().into_owned();
    let terminals: [(&str, &[&str]); 7] = [
        ("x-terminal-emulator", &["-e"]),
        ("gnome-terminal", &["--"]),
        ("konsole", &["-e"]),
        ("xfce4-terminal", &["-x"]),
        ("kitty", &[]),
        ("alacritty", &["-e"]),
        ("xterm", &["-e"]),
    ];
    for (terminal, flags) in terminals {
        if Command::new(terminal).args(flags).arg(&path).spawn().is_ok() {
            return Ok(());
        }
    }
    Err(Error::msg("No terminal program was found to run the setup in. Use Copy command and paste it into a terminal instead."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_settings_reach_the_container() {
        let ok = env_file(&[("OPENVPN_USER".into(), "abc+f2".into()), ("OPENVPN_PASSWORD".into(), "p@ss 'word\" $HOME `x`".into())]).unwrap();
        assert_eq!(ok, "OPENVPN_USER=abc+f2\nOPENVPN_PASSWORD=p@ss 'word\" $HOME `x`\n");
        assert!(env_file(&[("OPENVPN_USER".into(), "a\nHTTPPROXY=off".into())]).is_err(), "a value cannot add a line");
        assert!(env_file(&[("bad name".into(), "x".into())]).is_err());
        assert!(env_file(&[("X; rm -rf".into(), "x".into())]).is_err());
    }

    #[test]
    fn the_scripts_name_the_right_things_and_never_hold_secrets() {
        if let Ok(dir) = std::env::var("RELAYINBOX_DUMP_SCRIPTS") {
            std::fs::write(format!("{dir}/start-vpn.sh"), unix_script("/tmp/rivpn/vpn.env")).unwrap();
            std::fs::write(format!("{dir}/start-vpn.ps1"), windows_script("C:\\Temp\\vpn.env")).unwrap();
        }
        for script in [unix_script("/tmp/RelayInbox-vpn/vpn.env"), windows_script("C:\\Temp\\RelayInbox-vpn\\vpn.env")] {
            assert!(script.contains("--env-file") && script.contains(CONTAINER) && script.contains(IMAGE));
            assert!(script.contains("127.0.0.1:8888:8888"), "the proxy is only reachable from this computer");
            assert!(!script.contains("OPENVPN_PASSWORD"), "secrets live in the settings file, which the script deletes");
        }
    }
}
