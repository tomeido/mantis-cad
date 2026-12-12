MantisCAD Review 0.1.0-beta.1  |  Rhino 8 + Grasshopper 1
Windows x64  ·  Rhino 8.21 이상인 8.x 버전  ·  .NET 8

한국어

공개 베타입니다. 실제 Rhino와 Grasshopper에서의 검증이 남아 있습니다.
먼저 예제나 작업 파일의 사본을 사용하세요.

1. Rhino와 Grasshopper를 모두 종료하고 ZIP 파일의 압축을 전부 푸세요.
2. 압축을 푼 폴더에서 Install.cmd를 더블클릭하세요. .yak 파일은 같은
   폴더에 그대로 두세요. 파일을 확인할 수 없거나 실행이 차단되면
   보안 설정을 바꾸지 말고 아래 수동 설치 안내를 확인하세요.
3. 설치 후 Rhino를 열고 MantisCADReview를 실행하세요.
   조명 예제를 선택하고 화면 맞춤을 누른 뒤 두 안을 겹쳐 보세요.
   Grasshopper에서는 MantisCAD > Review > MantisCAD Capture에
   형상을 연결하고 우클릭하여 저장하세요.

이 설치 과정에는 McNeel 계정이나 관리자 권한이 필요하지 않습니다.
Rhino의 라이선스 요건은 그대로 적용됩니다. 설치 프로그램은 .yak의
SHA-256을 확인한 뒤 Rhino 8에 포함된 Yak.exe를 사용합니다.
같은 버전은 다시 설치하지 않습니다. 다른 버전이 있으면 중지합니다.
Rhino 설치 폴더가 기본 경로와 다르면 아래 수동 설치 안내를 참고하세요.

제거하려면 Rhino를 종료하고 아래 PowerShell 명령을 실행하세요.
개인 파일과 서명 키는 남습니다. .mantis-key 파일은 공유하지 마세요.

English

This public beta still needs interactive testing in Rhino and Grasshopper.
Use the samples or copies of your work. You need Windows x64, Rhino 8.21
or a later 8.x release and .NET 8.

1. Close all Rhino and Grasshopper windows. Extract the entire ZIP.
2. Double-click Install.cmd in the extracted folder. Keep the .yak beside it.
   If you cannot verify the files or your system blocks the script, keep
   your security settings and consult the manual installation guide below.
3. Start Rhino, run MantisCADReview and choose Lamp. Select Fit in view
   and try the overlay. In Grasshopper, connect geometry to MantisCAD >
   Review > MantisCAD Capture and right-click the component to save.

The local installation requires no McNeel login or elevated privileges.
Normal Rhino licensing requirements still apply. The installer checks
the .yak SHA-256 and uses the Yak.exe included with Rhino 8. It skips the
same version and stops if another version is present. For a custom Rhino
path, follow the manual guide below.

To remove the plug-in, close Rhino and run the following PowerShell command.
Personal files and signing keys remain. Keep .mantis-key files private.

제거 / Uninstall (PowerShell)
& "$env:ProgramFiles\Rhino 8\System\Yak.exe" uninstall MantisCAD-Review

수동 설치 / Manual installation
https://github.com/tomeido/mantis-cad/blob/rhino-v0.1.0-beta.1/docs/RHINO_REVIEW.md#install

공식 배포 파일 및 SHA256SUMS / Official files and SHA256SUMS
https://github.com/tomeido/mantis-cad/releases/tag/rhino-v0.1.0-beta.1

사용 후기 / Feedback
https://github.com/tomeido/mantis-cad/issues/357
