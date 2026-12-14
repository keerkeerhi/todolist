; NSIS 安装钩子：安装/升级结束后兜底校正桌面快捷方式。
; 背景：目标文件若在安装后被安全软件隔离删除，快捷方式会变成“目标为空”的死链接；
; 另外安装向导里若不勾选“创建桌面快捷方式”，也不会生成快捷方式。
; 这里无条件按真实安装目录重建一次，保证装完一定有一条指向 $INSTDIR 的可用快捷方式。

!macro NSIS_HOOK_POSTINSTALL
  Delete "$DESKTOP\${PRODUCTNAME}.lnk"
  CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
!macroend