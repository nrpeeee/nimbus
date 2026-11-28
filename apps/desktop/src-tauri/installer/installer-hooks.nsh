BrandingText "Nimbus"

; Wording
!define MUI_WELCOMEPAGE_TITLE "Welcome to Nimbus"
!define MUI_WELCOMEPAGE_TEXT "Your media library, organized in one place.$\r$\n$\r$\nSetup will install Nimbus on this computer. It only takes a moment.$\r$\n$\r$\nClick Next to continue."
!define MUI_FINISHPAGE_TITLE "Nimbus is ready"
!define MUI_FINISHPAGE_TEXT "Nimbus has been installed.$\r$\n$\r$\nClick Finish to close Setup."

!macro NSIS_HOOK_POSTINSTALL
  ; Allow inbound TCP on any ephemeral port for the embedded Axum media bridge
  nsExec::ExecToLog 'netsh advfirewall firewall delete rule name="Nimbus Cast Media Bridge"'
  nsExec::ExecToLog 'netsh advfirewall firewall add rule name="Nimbus Cast Media Bridge" dir=in action=allow program="$INSTDIR\Nimbus.exe" enable=yes profile=private,public protocol=TCP'

  ; Allow inbound UDP 5353 for mDNS Chromecast discovery
  nsExec::ExecToLog 'netsh advfirewall firewall delete rule name="Nimbus Cast mDNS Discovery"'
  nsExec::ExecToLog 'netsh advfirewall firewall add rule name="Nimbus Cast mDNS Discovery" dir=in action=allow program="$INSTDIR\Nimbus.exe" enable=yes profile=private,public protocol=UDP localport=5353'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  nsExec::ExecToLog 'netsh advfirewall firewall delete rule name="Nimbus Cast Media Bridge"'
  nsExec::ExecToLog 'netsh advfirewall firewall delete rule name="Nimbus Cast mDNS Discovery"'
!macroend
