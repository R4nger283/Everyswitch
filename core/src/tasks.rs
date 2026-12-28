//! The part of the Windows task scheduler that starts programs at logon.

use windows::Win32::Foundation::VARIANT_BOOL;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::TaskScheduler::{
    IExecAction, IRegisteredTask, ITaskFolder, ITaskService, TASK_ENUM_HIDDEN, TASK_TRIGGER_BOOT, TASK_TRIGGER_LOGON,
    TASK_TRIGGER_TYPE2, TaskScheduler,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, Interface};

use crate::{Result, win};

pub struct Task {
    pub path: String,
    pub name: String,
    pub command: String,
    pub enabled: bool,
}

fn root() -> windows::core::Result<ITaskFolder> {
    win::init_com();
    let nobody = VARIANT::default();
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        service.Connect(&nobody, &nobody, &nobody, &nobody)?;
        service.GetFolder(&BSTR::from("\\"))
    }
}

/// Tasks that programs added to start themselves. Those of Windows itself are left out.
pub fn at_logon() -> Result<Vec<Task>> {
    let mut found = Vec::new();
    let mut folders = vec![root()?];
    while let Some(folder) = folders.pop() {
        unsafe {
            let below = folder.GetFolders(0)?;
            for i in 1..=below.Count()? {
                let child = below.get_Item(&VARIANT::from(i))?;
                if !is_windows_own(&child.Path()?.to_string()) {
                    folders.push(child);
                }
            }
            let tasks = folder.GetTasks(TASK_ENUM_HIDDEN.0)?;
            for i in 1..=tasks.Count()? {
                if let Ok(Some(task)) = tasks.get_Item(&VARIANT::from(i)).and_then(|task| read(&task)) {
                    found.push(task);
                }
            }
        }
    }
    Ok(found)
}

pub fn is_windows_own(path: &str) -> bool {
    path.to_lowercase().starts_with(r"\microsoft")
}

/// `None` when the task has nothing to do with logging on.
unsafe fn read(task: &IRegisteredTask) -> windows::core::Result<Option<Task>> {
    let definition = task.Definition()?;
    let triggers = definition.Triggers()?;
    let mut count = 0;
    triggers.Count(&mut count)?;
    let mut starts = false;
    for i in 1..=count {
        let mut kind = TASK_TRIGGER_TYPE2::default();
        triggers.get_Item(i)?.Type(&mut kind)?;
        starts |= kind == TASK_TRIGGER_BOOT || kind == TASK_TRIGGER_LOGON;
    }
    if !starts {
        return Ok(None);
    }
    let actions = definition.Actions()?;
    actions.Count(&mut count)?;
    let mut command = String::new();
    for i in 1..=count {
        if let Ok(action) = actions.get_Item(i)?.cast::<IExecAction>() {
            let (mut path, mut arguments) = (BSTR::new(), BSTR::new());
            action.Path(&mut path)?;
            action.Arguments(&mut arguments)?;
            command = format!("{path} {arguments}").trim().to_owned();
            break;
        }
    }
    Ok(Some(Task {
        path: task.Path()?.to_string(),
        name: task.Name()?.to_string(),
        command,
        enabled: task.Enabled()?.as_bool(),
    }))
}

pub fn is_enabled(path: &str) -> Result<bool> {
    unsafe { Ok(root()?.GetTask(&BSTR::from(path))?.Enabled()?.as_bool()) }
}

pub fn set_enabled(path: &str, enabled: bool) -> Result<()> {
    unsafe { Ok(root()?.GetTask(&BSTR::from(path))?.SetEnabled(VARIANT_BOOL::from(enabled))?) }
}
