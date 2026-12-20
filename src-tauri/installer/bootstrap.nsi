; NSIS is only the self-extracting bootstrap. The packaged VStarstrap binary runs
; a separate, least-privilege Tauri builder for the wizard, not the launcher.
Target {{installer_target}}
Unicode {{unicode}}
ManifestDPIAware true
ManifestDPIAwareness PerMonitorV2
RequestExecutionLevel user
SetCompressor /SOLID {{compression}}
SilentInstall silent
SilentUnInstall silent
Name "{{product_name}}"
OutFile "{{out_file}}"
Icon "{{installer_icon}}"
UninstallIcon "{{installer_icon}}"
VIProductVersion "{{version_with_build}}"
VIAddVersionKey "ProductName" "{{product_name}}"
VIAddVersionKey "FileDescription" "VStarstrap. 安装程序"
VIAddVersionKey "FileVersion" "{{version}}"
VIAddVersionKey "LegalCopyright" "{{copyright}}"
{{#if uninstaller_sign_cmd}}
!uninstfinalize '{{uninstaller_sign_cmd}}'
{{/if}}
!include FileFunc.nsh
!include LogicLib.nsh
!include x64.nsh
!include WordFunc.nsh

; Keep the runtime prerequisite from Tauri's stock Windows bundle.
!define INSTALLWEBVIEW2MODE "{{install_webview2_mode}}"
!define WEBVIEW2INSTALLERARGS "{{webview2_installer_args}}"
!define WEBVIEW2BOOTSTRAPPERPATH "{{webview2_bootstrapper_path}}"
!define WEBVIEW2INSTALLERPATH "{{webview2_installer_path}}"
!define MINIMUMWEBVIEW2VERSION "{{minimum_webview2_version}}"
Var UpdateMode
LangString webview2Downloading 0 "正在下载 WebView2"
LangString webview2DownloadSuccess 0 "WebView2 下载完成"
LangString webview2DownloadError 0 "WebView2 下载失败"
LangString installingWebview2 0 "正在安装 WebView2"
LangString webview2InstallSuccess 0 "WebView2 已安装"
LangString webview2InstallError 0 "WebView2 安装失败"
LangString webview2AbortError 0 "请先安装 Microsoft Edge WebView2 运行时。"
!include "webview2.nsh"

; Keep command-line installs noninteractive, including paths with spaces (/D=).
!macro RunWizard MODE
  ${GetParameters} $0
  StrCpy $1 ""
  ${GetOptions} $0 "/S" $2
  ${IfNot} ${Errors}
    StrCpy $1 "--quiet"
  ${EndIf}
  ${GetOptions} $0 "/P" $2
  ${IfNot} ${Errors}
    StrCpy $1 "--quiet"
  ${EndIf}
  ${GetOptions} $0 "/NS" $2
  ${IfNot} ${Errors}
    StrCpy $1 "$1 --no-shortcuts"
  ${EndIf}
  ${GetOptions} $0 "/R" $2
  ${IfNot} ${Errors}
    StrCpy $1 "$1 --run"
  ${EndIf}
  ${GetOptions} $0 "/UPDATE" $2
  ${IfNot} ${Errors}
    StrCpy $1 "$1 --self-update"
  ${EndIf}
  ${GetOptions} $0 "/ALLOWCHANGE" $2
  ${IfNot} ${Errors}
    StrCpy $1 "$1 --allow-version-change"
  ${EndIf}
  ClearErrors
  ExecWait '"$PLUGINSDIR\VStarstrapInstaller.exe" --vstarstrap-${MODE} "$INSTDIR" $1' $2
  ${If} ${Errors}
    SetErrorLevel 1
    MessageBox MB_ICONSTOP "无法启动 VStarstrap. 安装程序，请重新下载安装包。"
  ${Else}
    SetErrorLevel $2
  ${EndIf}
!macroend

Section Install
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  File "/oname=VStarstrapInstaller.exe" "{{main_binary_path}}"
  {{#each resources_dirs}}
  CreateDirectory "$PLUGINSDIR\\{{this}}"
  {{/each}}
  {{#each resources}}
  File /a "/oname={{this.[1]}}" "{{no-escape @key}}"
  {{/each}}
  WriteUninstaller "$PLUGINSDIR\uninstall.exe"
  !insertmacro RunWizard setup
SectionEnd

Section Uninstall
  ; NSIS already moved the uninstaller out of the install directory. Copy the
  ; UI host as well so Windows does not keep the files being removed mapped.
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  CopyFiles /SILENT "$INSTDIR\vstarstrap.exe" "$PLUGINSDIR"
  Rename "$PLUGINSDIR\vstarstrap.exe" "$PLUGINSDIR\VStarstrapInstaller.exe"
  IfFileExists "$INSTDIR\WebView2Loader.dll" 0 +2
    CopyFiles /SILENT "$INSTDIR\WebView2Loader.dll" "$PLUGINSDIR"
  !insertmacro RunWizard uninstall
SectionEnd

Function .onInstFailed
  SetErrorLevel 1
  MessageBox MB_ICONSTOP "安装程序初始化失败。请检查磁盘空间和 WebView2 运行时。"
FunctionEnd
