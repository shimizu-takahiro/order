use super::Window;
use anyhow::{ensure, Context, Result};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::HWND,
    System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    },
    UI::Accessibility::{
        CUIAutomation8, IUIAutomation2, IUIAutomationTextPattern, UIA_DocumentControlTypeId,
        UIA_EditControlTypeId, UIA_TextPatternId, UIA_CONTROLTYPE_ID,
    },
};

const MAX_TEXT_UNITS: usize = 32_768;
const PROVIDER_TIMEOUT_MS: u32 = 250;
const PROBE_LIMIT: Duration = Duration::from_secs(1);

struct Apartment;

impl Apartment {
    fn enter() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

struct Probe<'a> {
    target: &'a Window,
    start: Instant,
}

impl Probe<'_> {
    fn check(&self) -> Result<()> {
        ensure!(
            self.start.elapsed() < PROBE_LIMIT,
            "The previous app did not respond in time"
        );
        ensure!(
            self.target.selection_target_is_current(),
            "The previous text field changed"
        );
        Ok(())
    }

    fn query<T>(&self, query: impl FnOnce() -> windows::core::Result<T>) -> Result<T> {
        self.check()?;
        let value = query()?;
        self.check()?;
        Ok(value)
    }
}

pub(super) fn selection(target: &Window) -> Result<String> {
    let probe = Probe {
        target,
        start: Instant::now(),
    };
    probe.check()?;
    let _apartment = Apartment::enter().context("Start UI Automation on the selection worker")?;
    unsafe {
        let client: IUIAutomation2 =
            probe.query(|| CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER))?;
        client.SetConnectionTimeout(PROVIDER_TIMEOUT_MS)?;
        client.SetTransactionTimeout(PROVIDER_TIMEOUT_MS)?;

        // The HWND came from the focused app before Order was shown. Never
        // search the desktop or substitute a different accessibility element.
        let hwnd = HWND(target.focus.hwnd());
        let element = probe
            .query(|| client.ElementFromHandle(hwnd))
            .context("The previous app did not expose a text field for its focused window")?;
        let actual_window = probe.query(|| element.CurrentNativeWindowHandle())?;
        let actual_process = probe.query(|| element.CurrentProcessId())?;
        ensure!(
            actual_window == hwnd && actual_process as u32 == target.focus.process,
            "The previous app did not identify the focused text field"
        );
        let control = probe.query(|| element.CurrentControlType())?;
        check_element(
            control,
            probe.query(|| element.CurrentIsPassword())?.as_bool(),
        )?;
        let pattern: IUIAutomationTextPattern = probe
            .query(|| element.GetCurrentPatternAs(UIA_TextPatternId))
            .context("The previous text field does not expose its selection")?;
        let ranges = probe.query(|| pattern.GetSelection())?;
        ensure!(
            probe.query(|| ranges.Length())? == 1,
            "Select a single text range in the previous app"
        );
        let range = probe.query(|| ranges.GetElement(0))?;
        let owner = probe.query(|| range.GetEnclosingElement())?;
        ensure!(
            probe
                .query(|| client.CompareElements(&element, &owner))?
                .as_bool(),
            "The application could not identify the selected text field"
        );
        check_element(
            control,
            probe.query(|| owner.CurrentIsPassword())?.as_bool(),
        )?;
        let text = probe.query(|| range.GetText(MAX_TEXT_UNITS as i32 + 1))?;
        bounded_text(&text)
    }
}

fn check_element(control: UIA_CONTROLTYPE_ID, password: bool) -> Result<()> {
    ensure!(!password, "The previous text field is protected");
    ensure!(
        control == UIA_EditControlTypeId || control == UIA_DocumentControlTypeId,
        "The previous app did not expose a readable text field"
    );
    Ok(())
}

fn bounded_text(units: &[u16]) -> Result<String> {
    ensure!(
        units.len() <= MAX_TEXT_UNITS,
        "The selected text is too long"
    );
    let text = String::from_utf16(units)?;
    ensure!(
        !text.trim().is_empty() && !text.contains('\0'),
        "Select text in the previous app first"
    );
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Accessibility::UIA_PaneControlTypeId;

    #[test]
    fn only_edit_and_document_controls_without_passwords_are_readable() {
        assert!(check_element(UIA_EditControlTypeId, false).is_ok());
        assert!(check_element(UIA_DocumentControlTypeId, false).is_ok());
        assert!(check_element(UIA_EditControlTypeId, true).is_err());
        assert!(check_element(UIA_PaneControlTypeId, false).is_err());
    }

    #[test]
    fn selection_requires_complete_nonempty_utf16_within_the_limit() {
        let text = "雪 🐈\nline two";
        assert_eq!(
            bounded_text(&text.encode_utf16().collect::<Vec<_>>()).unwrap(),
            text
        );
        assert!(bounded_text(&[]).is_err());
        assert!(bounded_text(&[0xd83d]).is_err());
        assert!(bounded_text(&[0, 65]).is_err());
        assert!(bounded_text(&vec![65; MAX_TEXT_UNITS + 1]).is_err());
    }
}
