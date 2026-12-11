//! Explicit lifetime ownership of a spawned process tree.
//! process-wrap supplies a suspended start and per-child Windows Job Object.
//! Explicit termination is required even if the primary child has already exited.
use process_wrap::tokio::{TokioChildWrapper,TokioCommandWrap};
use std::{io::Result,ops::{Deref,DerefMut},process::ExitStatus};
pub(crate) struct OwnedChild(Box<dyn TokioChildWrapper>,bool);
impl OwnedChild{
    pub(crate) fn spawn(command:&mut TokioCommandWrap)->Result<Self>{command.spawn().map(|child|Self(child,false))}
    pub(crate) fn terminate(&mut self)->Result<()>{if !self.1{self.0.start_kill()?;self.1=true;}Ok(())}
    /// Supervisor observes the root process, not the lifetime of its descendants.
    pub(crate) fn try_wait_root(&mut self)->Result<Option<ExitStatus>>{self.0.inner_mut().try_wait()}
    pub(crate) async fn wait_root(&mut self)->Result<ExitStatus>{self.0.inner_mut().wait().await}
}
impl Deref for OwnedChild{
    type Target=dyn TokioChildWrapper;
    fn deref(&self)->&Self::Target{self.0.as_ref()}
}
impl DerefMut for OwnedChild{
    fn deref_mut(&mut self)->&mut Self::Target{self.0.as_mut()}
}
impl Drop for OwnedChild{
    fn drop(&mut self){
        // Terminate only this command's job/process group, never enumerate or
        // kill by name/PID. Do not rely solely on a library handle's Drop.
        let _=self.terminate();
    }
}
/// Construct a suspended, job-owned Windows process (or an owned Unix group).
pub(crate) fn command(cmd:tokio::process::Command,hide_console:bool)->TokioCommandWrap{
    use process_wrap::tokio::KillOnDrop;
    let mut wrapped=TokioCommandWrap::from(cmd);wrapped.wrap(KillOnDrop);
    #[cfg(windows)]{
        use process_wrap::tokio::{CreationFlags,JobObject};
        if hide_console{wrapped.wrap(CreationFlags(windows::Win32::System::Threading::CREATE_NO_WINDOW));}
        wrapped.wrap(JobObject);
    }
    #[cfg(unix)]{let _=hide_console;wrapped.wrap(process_wrap::tokio::ProcessGroup::leader());}
    wrapped
}
