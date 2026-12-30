//! Only the owner of the reserved endpoint can acknowledge an update.
//! An occupied endpoint that cannot answer is never treated as a free slot.
use super::*;
use anyhow::bail;
use review_agent::transport::{InstalledEndpoint, call};
use std::{
  ffi::OsString,
  os::windows::{
    ffi::OsStringExt,
    io::{AsRawHandle, FromRawHandle, OwnedHandle},
  },
};
use windows_sys::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::*};

pub(super) struct Running(OwnedHandle);

#[allow(unsafe_code)]
impl Running {
  fn open(view: &Value, builds: &Path) -> Result<Self> {
    let pid = view["process_id"]
      .as_u64()
      .context("Missing viewer PID")?
      .try_into()?;
    let build = view["build"].as_str().context("Missing viewer build")?;
    ensure!(
      installation::valid_build(build) && view["offscreen"] == false && pid > 1,
      "Unknown viewer"
    );
    let mut buffer = vec![0; 32768];
    let mut n = buffer.len() as u32;
    // SAFETY: Hold a query and wait handle for this specific process,
    // even if its ID is later reused. No terminate right is requested.
    let handle = unsafe {
      let raw = OpenProcess(
        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
        0,
        pid,
      );
      if raw.is_null() {
        return Err(std::io::Error::last_os_error().into());
      }
      let handle = OwnedHandle::from_raw_handle(raw);
      if QueryFullProcessImageNameW(raw, PROCESS_NAME_WIN32, buffer.as_mut_ptr(), &mut n) == 0 {
        return Err(std::io::Error::last_os_error().into());
      }
      handle
    };
    let exe = PathBuf::from(OsString::from_wide(&buffer[..n as usize]));
    ensure!(
      installation::slot(&exe, build)?.canonicalize()? == builds.canonicalize()?,
      "The active viewer belongs to another installation"
    );
    Ok(Self(handle))
  }

  fn exited(&self, timeout_ms: u32) -> bool {
    // SAFETY: The process handle remains owned by self for this call.
    unsafe { WaitForSingleObject(self.0.as_raw_handle(), timeout_ms) == WAIT_OBJECT_0 }
  }

  pub(super) fn wait(self) -> Result<()> {
    ensure!(self.exited(INFINITE), "Could not supervise the viewer");
    Ok(())
  }
}

pub(super) fn request(socket: &Path, value: Value) -> Result<Value> {
  let reply = call(socket, &serde_json::to_vec(&value)?)?;
  ensure!(reply.ok, "Viewer refused {}", value["op"]);
  reply.data.context("Missing viewer response")
}

fn view(socket: &Path) -> Result<Value> {
  request(socket, json!({"op":"view"}))
}

pub(super) fn ready(child: &mut Child, socket: &Path, build: &str, hidden: bool) -> Result<Value> {
  let deadline = Instant::now() + Duration::from_secs(60);
  loop {
    if let Some(code) = child.try_wait()? {
      bail!("Viewer exited during startup ({code})");
    }
    if let Ok(status) = view(socket) {
      ensure!(
        status["process_id"] == child.id()
          && status["build"] == build
          && status["offscreen"] == hidden,
        "Unexpected process on viewer endpoint"
      );
      if hidden {
        ensure!(
          status["active"] == false && status["visible"] == false,
          "Test window must stay hidden and inactive"
        );
      }
      if status["ready"] == true && (hidden || status["visible"] == true) {
        return Ok(status);
      }
    }
    ensure!(Instant::now() < deadline, "Viewer did not become ready");
    thread::sleep(Duration::from_millis(100));
  }
}

fn owner(control: &Path) -> Result<Option<Value>> {
  if InstalledEndpoint::available(control)? {
    return Ok(None);
  }
  let socket = control.join("review.sock");
  for _ in 0..3 {
    if let Ok(status) = view(&socket) {
      return Ok(Some(status));
    }
    thread::sleep(Duration::from_millis(500));
  }
  bail!("The installed window is busy. Its session is still reserved.")
}

fn same(old: &Value, new: &Value, fields: &[&str]) -> bool {
  fields
    .iter()
    .all(|&key| old.get(key).is_some_and(|v| new.get(key) == Some(v)))
}

fn check_receipt(saved: &Value, old: &Value, build: &str) -> Result<()> {
  let receipt = &saved["resume"]["handoff"];
  ensure!(
    same(
      old,
      receipt,
      &[
        "build",
        "process_id",
        "token",
        "working_id",
        "project_id",
        "update_instance"
      ]
    ) && receipt["replacement"] == build
      && saved["resume"]["token"] == old["token"]
      && saved["selection"]["working_id"] == old["working_id"]
      && saved["selection"]["source"] == receipt["source"]
      && saved["selection"]["source_at"] == receipt["at"]
      && saved["resume"]["sequence"] == receipt["sequence"]
      && receipt["at"]["scale"].as_u64().is_some_and(|n| n > 0),
    "Missing matching update receipt"
  );
  Ok(())
}

fn resumed(saved: &Value, status: &Value) -> bool {
  let resume = &saved["resume"];
  let receipt = &resume["handoff"];
  status["process_id"] != receipt["process_id"]
    && same(
      receipt,
      status,
      &[
        "token",
        "working_id",
        "project_id",
        "source",
        "sequence",
        "at",
        "zoom",
        "timeline_start",
      ],
    )
    && (status["mode"] == receipt["mode"]
      || (status["mode"].is_null()
        && !status["source"].is_null()
        && status["view_modes"] == json!([])
        && receipt["mode"] == "camera"))
    && same(resume, status, &["reference", "sequence_at"])
    && (status["reference"].is_null()
      || !status["source"].is_null()
      || resume["alignment"] == status["alignment"])
}

fn handoff(old: &Value, running: &Running, data: &Path, build: &str) -> Result<Value> {
  let socket = data.join("control/review.sock");
  let current = view(&socket)?;
  ensure!(
    same(old, &current, &["process_id", "build", "update_instance"])
      && current["update_supported"] == true
      && current["update_instance"].is_string()
      && current["offscreen"] == false,
    "The running session changed"
  );
  let request = json!({"op":"handoff_update", "process_id":current["process_id"],
    "build":current["build"], "token":current["token"], "replacement":build});
  // Never send a second handoff on timeout. Only a saved receipt paired
  // with a normal exit can recover a lost acknowledgement.
  let reply = call(&socket, &serde_json::to_vec(&request)?);
  if let Ok(reply) = &reply
    && !reply.ok
  {
    let code = reply.error.as_ref().and_then(|e| e["code"].as_str());
    ensure!(
      matches!(code, Some("viewer_timeout" | "io_error")),
      "The viewer cannot hand off now. The running session was left open."
    );
  }
  ensure!(
    running.exited(90000),
    "Wait for the previous viewer to finish closing"
  );
  let path = data.join("current.workspace");
  inspect(&path, false)?;
  let saved: Value = serde_json::from_reader(fs::File::open(path)?)?;
  check_receipt(&saved, &current, build)?;
  if let Ok(reply) = reply
    && reply.ok
  {
    ensure!(
      reply.data.as_ref() == Some(&saved["resume"]["handoff"]),
      "Update receipt changed"
    );
  }
  Ok(saved)
}

pub(super) fn launch(data: &Path, directory: &Path, build: &str) -> Result<Running> {
  let control = data.join("control");
  let slot = directory.parent().unwrap();
  let mut command = Command::new(directory.join(VIEWER));
  command.current_dir(directory).arg("--no-activate");
  let mut receipt = None;
  if let Some(status) = owner(&control)? {
    let running = Running::open(&status, slot)?;
    if status["build"] == build {
      println!("Clip Review V2 {build} is already running.");
      return Ok(running);
    }
    receipt = Some(handoff(&status, &running, data, build)?);
    for (name, low, high) in [("width", 860., 4096.), ("height", 560., 2400.)] {
      if let Some(dimension) = status[name].as_f64() {
        command
          .arg(format!("--{name}"))
          .arg(dimension.round().clamp(low, high).to_string());
      }
    }
  }
  ensure!(
    InstalledEndpoint::available(&control)?,
    "Another viewer started during the update"
  );
  installation::verify(slot, build)?;
  let mut child = command.spawn()?;
  let status = ready(&mut child, &control.join("review.sock"), build, false)?;
  let running = Running::open(&status, slot)?;
  ensure!(
    status["update_supported"] == true,
    "Viewer opened a fallback workspace"
  );
  if let Some(saved) = receipt {
    ensure!(
      resumed(&saved, &status),
      "Check the restored project, comparison and viewing position"
    );
  }
  println!(
    "Clip Review V2 {build} is ready. Installed viewer PID {}.",
    child.id()
  );
  Ok(running)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn update_acknowledgement_and_selected_picture_are_independently_checked() -> Result<()> {
    let old = json!({"build":"1234567890aa","process_id":12,"token":"edit",
      "working_id":"work","project_id":"project","update_instance":"session"});
    let mut receipt = old.clone();
    receipt["replacement"] = json!("1234567890bb");
    receipt["source"] = Value::Null;
    receipt["sequence"] = json!("film");
    receipt["at"] = json!({"ticks":5,"scale":1});
    receipt["zoom"] = json!(2.5);
    receipt["timeline_start"] = json!(0.1);
    receipt["mode"] = json!("camera");
    let mut saved = json!({
      "selection":{"working_id":"work","source":null,"source_at":receipt["at"]},
      "resume":{"handoff":receipt,"token":"edit","sequence":"film","sequence_at":receipt["at"],
        "reference":{"kind":"before_grade","owner":"wide","pass":"look"},"alignment":"placement"}
    });
    check_receipt(&saved, &old, "1234567890bb")?;
    assert!(check_receipt(&saved, &old, "1234567890cc").is_err());
    let mut next = receipt;
    next["process_id"] = json!(13);
    for key in ["sequence_at", "reference", "alignment"] {
      next[key] = saved["resume"][key].clone();
    }
    assert!(resumed(&saved, &next));
    next["reference"]["pass"] = json!("other");
    assert!(!resumed(&saved, &next));
    saved["resume"]["handoff"]["update_instance"] = json!("other");
    assert!(check_receipt(&saved, &old, "1234567890bb").is_err());
    Ok(())
  }
}
