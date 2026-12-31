use rustix::net::{
    recvmsg, sendmsg, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags,
};
use std::os::unix::net::UnixStream;
use std::{
    fs::File,
    io::{IoSlice, IoSliceMut},
    mem::MaybeUninit,
    os::fd::AsFd,
};
pub(super) fn receive(prev: &UnixStream) -> Option<(File, usize)> {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let mut passed = [0];
    if recvmsg(
        prev,
        &mut [IoSliceMut::new(&mut passed)],
        &mut control,
        #[cfg(target_os = "linux")]
        RecvFlags::CMSG_CLOEXEC,
        #[cfg(target_os = "macos")]
        RecvFlags::empty(),
    )
    .ok()?
    .bytes
        != 1
    {
        return None;
    }
    let RecvAncillaryMessage::ScmRights(mut fds) = control.drain().next()? else {
        return None;
    };
    let f = File::from(fds.next()?);
    if !super::platform::valid(&f) {
        return None;
    }
    #[cfg(target_os = "macos")]
    if f.metadata().ok()?.len() > super::MAX_BYTES {
        return None;
    }
    Some((f, passed[0] as usize))
}
pub(super) fn send(next: &UnixStream, file: &File, passed: usize) -> Option<()> {
    let fds = [file.as_fd()];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if !control.push(SendAncillaryMessage::ScmRights(&fds)) {
        return None;
    }
    (sendmsg(
        next,
        &[IoSlice::new(&[passed as u8])],
        &mut control,
        #[cfg(target_os = "linux")]
        SendFlags::NOSIGNAL,
        #[cfg(target_os = "macos")]
        SendFlags::empty(),
    )
    .ok()?
        == 1)
        .then_some(())
}
