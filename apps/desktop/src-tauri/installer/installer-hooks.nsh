; The Nimbus look for the Windows installer and uninstaller: standard light pages with the navy cloud
;  artwork in the sidebar and header, and Nimbus wording.
;
; Tauri's NSIS template includes this file before it defines its pages. It is wired up in
; tauri.windows.conf.json (bundle > windows > nsis > installerHooks) together with the images in this folder.
; Rebuild the images with scripts/make-installer-art.py. See docs/BUILDING.md, "Installer look".
;
; Deliberately NOT set: MUI_BGCOLOR / MUI_TEXTCOLOR / MUI_INSTFILESPAGE_COLORS. A dark page colour makes the
; finish-page checkboxes ("Run Nimbus", "Create desktop shortcut") unreadable, because NSIS draws them in the
; system text colour and the template gives no hook to recolour them.

; Replace the "Nullsoft Install System" footer text
BrandingText "Nimbus"

; Wording
!define MUI_WELCOMEPAGE_TITLE "Welcome to Nimbus"
!define MUI_WELCOMEPAGE_TEXT "Your media library, organized in one place.$\r$\n$\r$\nSetup will install Nimbus on this computer. It only takes a moment.$\r$\n$\r$\nClick Next to continue."
!define MUI_FINISHPAGE_TITLE "Nimbus is ready"
!define MUI_FINISHPAGE_TEXT "Nimbus has been installed.$\r$\n$\r$\nClick Finish to close Setup."
