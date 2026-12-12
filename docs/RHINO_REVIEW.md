# MantisCAD Review for Rhino · 0.1.0-beta.1

[English](#english) · [한국어](#한국어) · [Lamp and facade walkthrough](review/README.md) · [조명과 파사드 실습](review/ko.md)

[Download beta · 베타 다운로드](https://github.com/tomeido/mantis-cad/releases/tag/rhino-v0.1.0-beta.1) · [Lamp · 조명](https://domeido.asuscomm.com/mantis/#review/lamp) · [Facade · 파사드](https://domeido.asuscomm.com/mantis/#review/facade)

## English

**Public test build.** Windows CLI installation and removal have been tested. Interactive testing in Rhino and Grasshopper is pending. Start with copies of the supplied examples.

**Compare two design options in the Rhino viewport.** Capture selected Rhino objects or evaluated Grasshopper results in a local `.mantis` file. Start with the included lamp to see an 80 mm change without creating a signing key.

### Install the Windows preview

Use **Windows x64, Rhino 8.21 or a later Rhino 8 service release, and .NET 8**. Rhino 8.20 and later default to .NET 8. If your installation uses .NET Framework, check your other plug-ins before changing runtimes. Run `SetDotNetRuntime`, select .NET Core 8 and restart Rhino. See [McNeel’s runtime guide](https://developer.rhino3d.com/guides/rhinocommon/moving-to-dotnet-core/).

**[Windows ZIP](https://github.com/tomeido/mantis-cad/releases/download/rhino-v0.1.0-beta.1/MantisCAD-Review-0.1.0-beta.1-windows.zip)** · [SHA-256](https://github.com/tomeido/mantis-cad/releases/download/rhino-v0.1.0-beta.1/MantisCAD-Review-0.1.0-beta.1-windows.zip.sha256) · [Browser demo](https://tomeido.github.io/mantis-cad/)

With Rhino installed in its standard folder, close Rhino and Grasshopper, extract the entire ZIP and double-click **Install.cmd**. It checks the bundled .yak against the published SHA-256 before running Rhino’s Yak.exe. Keep all three files together. The script has no McNeel sign-in step. Rhino itself still requires a license. If the script is blocked or Rhino uses a custom location, use the manual instructions below and keep your security settings.

For manual installation, get the **.yak** and **SHA256SUMS** from the same trusted preview release. To try the examples without Rhino, extract the starter ZIP and open **MantisCAD-Review.html** in a current browser with WebGL 2. Keep the .yak intact. Close Rhino and Grasshopper, then [run the installation block below](#install). Use the local path even for this beta. The `--prerelease` flag belongs to package search. [McNeel’s Yak reference](https://developer.rhino3d.com/guides/yak/yak-cli-reference/) describes both commands.

### First comparison

1. Restart Rhino, run `MantisCADReview` and choose **Lamp · 240 → 320 → Fit in view**. Try **A only**, **B only**, then **A + B overlay**. Orange is A, mint is B. **Off** clears the preview.
2. To record your own work, select objects and choose **Save selection…**. Create or restore a signing key, enter a note and save a **New review** outside the installation folder. After editing the original, capture the full selection again and pick **Add revision**. Choose A and B, then **Compare**.
3. In Grasshopper, add **MantisCAD → Review → MantisCAD Capture**. Connect final geometry to **G**, and optionally matching names and numbers to **N** and **V**. **C** reports the count. Right-click the component and choose **Capture in MantisCAD…**. Recomputing alone never saves. See the [two sample exercises](review/README.md).

**Keep your source files.** Each revision records the complete selection. Omitting objects removes them from the next view while retaining older versions. Curves become polylines and surfaces become triangle meshes in millimetres. Use the source model for precision measurements and further edits. The 32 MiB limit includes history. If a file changed elsewhere, reopen it before saving. For a missing command, check the version with `& $yak list` in the same PowerShell session, verify the runtime and restart Rhino.

### Share and recover

- **Export copy…** includes every revision, object IDs, geometry, variables, notes, display names and public keys. A signed review is readable by anyone holding the file. Start a new review to share just one selection. **Copy invitation** copies text. Attach the file separately.
- Capture and comparison run locally. **Web viewer** opens the included offline page in your browser. A saved PNG can show the filename, author, note, signing key abbreviation and revision hash. The Review page reads files locally without uploading them. Check that the destination offers Review before sending an invitation. To confirm authorship, compare the public key with the author through a trusted channel. The samples use public demo keys.
- Choose **Signing key…** to back up your key to an encrypted `.mantis-key` with a unique password of at least eight characters. Keep both private and store them separately. In a fresh Windows profile choose **Restore from .mantis-key instead** before creating a new key. Restore cannot replace an existing key. Losing both the local key and a usable backup prevents further signatures with that key. Old reviews remain readable.
- [Uninstalling the plug-in](#uninstall) leaves personal files and the [Windows user-protected key](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata) at `%LOCALAPPDATA%\MantisCAD\Review\identity-v1.dpapi` in place. Use your own Windows account on shared computers.

## 한국어

**공개 테스트 버전입니다.** Windows 명령줄에서 설치와 제거를 확인했습니다. Rhino와 Grasshopper에서 실사용 검증은 남아 있습니다. 제공한 예제 사본으로 먼저 사용하세요.

**Rhino 뷰포트에서 설계안 두 개를 비교합니다.** 선택한 Rhino 객체나 Grasshopper의 계산 결과를 로컬 `.mantis` 파일에 기록합니다. 기본 조명 예제에서는 서명 키를 만들지 않고도 높이가 80 mm 달라진 모습을 볼 수 있습니다.

### Windows 프리뷰 설치

**Windows x64, Rhino 8.21 이상인 Rhino 8 버전, .NET 8**이 필요합니다. Rhino 8.20부터 기본 런타임은 .NET 8입니다. 기존에 .NET Framework를 선택했다면 다른 플러그인과의 호환성을 먼저 확인하세요. `SetDotNetRuntime`을 실행해 .NET Core 8을 선택하고 Rhino를 다시 시작합니다. [McNeel 런타임 안내](https://developer.rhino3d.com/guides/rhinocommon/moving-to-dotnet-core/)에서 설정 방법을 확인할 수 있습니다.

**[Windows ZIP 다운로드](https://github.com/tomeido/mantis-cad/releases/download/rhino-v0.1.0-beta.1/MantisCAD-Review-0.1.0-beta.1-windows.zip)** · [SHA-256](https://github.com/tomeido/mantis-cad/releases/download/rhino-v0.1.0-beta.1/MantisCAD-Review-0.1.0-beta.1-windows.zip.sha256) · [브라우저 데모](https://tomeido.github.io/mantis-cad/)

Rhino를 기본 경로에 설치했다면 Rhino와 Grasshopper를 종료한 뒤 ZIP을 전부 풀고 **Install.cmd**를 더블클릭하세요. 세 파일을 같은 폴더에 두세요. 설치 프로그램은 .yak 파일의 SHA-256을 공개된 값과 대조한 후 Rhino에 포함된 Yak.exe를 실행합니다. 설치 과정에서 McNeel 로그인을 요청하지 않습니다. Rhino 사용에는 라이선스가 필요합니다. 실행이 차단되거나 설치 경로가 다르면 보안 설정을 유지하고 [수동 설치](#install)를 이용하세요.

수동으로 설치하려면 신뢰하는 배포처에서 같은 프리뷰 버전의 **.yak**과 **SHA256SUMS**를 받으세요. Rhino 없이 먼저 보려면 스타터 ZIP을 풀고 WebGL 2를 지원하는 최신 브라우저에서 **MantisCAD-Review.html**을 여세요. .yak은 압축을 풀지 마세요. Rhino와 Grasshopper를 종료한 뒤 [아래 설치 명령](#install)을 실행하세요. 베타도 로컬 파일 경로로 설치합니다. `--prerelease`는 패키지를 검색할 때 쓰는 옵션입니다. [McNeel의 Yak 명령 안내](https://developer.rhino3d.com/guides/yak/yak-cli-reference/)에서 확인할 수 있습니다.

### 첫 비교

1. Rhino를 다시 시작하고 `MantisCADReview`를 실행하세요. **조명 · 240 → 320**을 선택하고 **화면 맞춤**을 누릅니다. **A만**, **B만**, **A + B 겹치기**를 차례로 선택하세요. A는 주황색, B는 민트색입니다. **끄기**를 누르면 미리보기가 사라집니다.
2. 직접 기록하려면 객체를 선택하고 **선택 저장…**을 누르세요. 서명 키를 만들거나 복원한 뒤 설명을 적고 **새 검토 파일**을 설치 폴더 밖에 저장합니다. 원본을 수정한 다음 검토할 객체 전체를 다시 선택해 **리비전 추가**로 저장하세요. A와 B를 지정하고 **비교**를 누릅니다.
3. Grasshopper에서 **MantisCAD → Review → MantisCAD Capture**를 추가합니다. 최종 형상은 **G**에 연결하세요. 필요하면 변수 이름은 **N**, 숫자는 **V**에 같은 순서로 연결합니다. **C**로 객체 수를 확인하고 컴포넌트를 우클릭해 **MantisCAD에서 캡처…**를 누릅니다. 다시 계산할 때는 자동 저장되지 않습니다. [조명과 파사드 실습](review/ko.md)을 따라 해 보세요.

**원본을 보관하세요.** 새 리비전에는 이번에 선택한 객체만 표시됩니다. 빠진 객체는 이전 기록에 남습니다. 곡선은 폴리라인으로, 곡면은 삼각형 메시로 근사하며 단위는 mm입니다. 정밀 측정과 편집에는 원본을 사용하세요. 파일 한도는 전체 이력을 포함해 32 MiB입니다. 다른 곳에서 파일이 바뀌면 다시 열어 저장하세요. 명령을 찾지 못하면 같은 PowerShell 창에서 `& $yak list`로 설치 버전을 확인하고 런타임을 점검한 뒤 Rhino를 다시 시작하세요.

### 공유와 복원

- **사본 내보내기…**에는 모든 리비전의 객체 ID, 형상, 변수, 설명, 표시 이름과 공개 키가 포함됩니다. 파일을 가진 사람은 누구나 내용을 읽을 수 있습니다. 현재 선택만 공유하려면 새 검토 파일을 만드세요. **초대 문구 복사** 후 파일은 별도로 첨부합니다.
- 캡처와 비교는 로컬에서 처리됩니다. **웹 뷰어**를 누르면 브라우저에서 패키지에 포함된 오프라인 페이지가 열립니다. PNG에는 파일명, 작성자, 설명, 공개 키 일부와 리비전 해시가 표시될 수 있습니다. 검토 페이지는 파일을 업로드하지 않고 기기에서 읽습니다. 초대 전 해당 주소에서 검토 기능이 열리는지 확인하세요. 작성자 확인이 필요하면 신뢰할 수 있는 경로로 받은 공개 키와 대조하세요. 예제는 공개된 데모 키로 서명했습니다.
- **서명 키…**에서 8자 이상의 고유 비밀번호로 암호화한 `.mantis-key` 백업을 만드세요. 백업과 비밀번호는 따로 보관하고 모두 비공개로 유지하세요. 새 Windows 프로필에서 키를 만들기 전에 **기존 .mantis-key에서 복원**을 선택하세요. 기존 키는 덮어쓸 수 없습니다. 로컬 키와 사용 가능한 백업을 모두 잃으면 같은 키로 다시 서명할 수 없습니다. 이전 기록은 계속 열 수 있습니다.
- [플러그인을 제거](#uninstall)해도 개인 파일과 [Windows 사용자 계정으로 보호한 키](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata)는 유지됩니다. 키는 `%LOCALAPPDATA%\MantisCAD\Review\identity-v1.dpapi`에 있습니다. 공용 PC에서는 개인 Windows 계정을 사용하세요.

## Install

Open PowerShell in the folder containing the .yak and SHA256SUMS. Adjust the Rhino path for a custom installation. The command checks the [SHA-256 hash](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.utility/get-filehash) before installation. Expect `MantisCAD-Review (0.1.0-beta.1)` in the list.

.yak과 SHA256SUMS가 있는 폴더에서 PowerShell을 여세요. Rhino 설치 위치가 다르면 경로를 수정하세요. 아래 명령은 SHA-256이 일치할 때만 설치합니다. 목록에서 `MantisCAD-Review (0.1.0-beta.1)`을 확인하세요.

```powershell
$yak = Join-Path $env:ProgramFiles 'Rhino 8\System\Yak.exe'
$name = 'MantisCAD-Review-0.1.0-beta.1-rh8_21-win.yak'
$package = (Resolve-Path -LiteralPath $name -ErrorAction Stop).Path
$hash = (Get-FileHash -LiteralPath $package -Algorithm SHA256 -ErrorAction Stop).Hash
if ((Get-Content -LiteralPath '.\SHA256SUMS' -ErrorAction Stop) -contains "$hash  $name") {
    & $yak install $package
    & $yak list
} else {
    throw 'SHA-256 mismatch. Check the release files.'
}
```

## Uninstall

Close Rhino, run these commands and restart Rhino. [McNeel’s package guide](https://developer.rhino3d.com/guides/yak/installing-and-managing-packages/) covers listing and removing packages. To roll back, install the previous trusted .yak with its matching filename and checksums.

Rhino를 종료하고 아래 명령을 실행한 뒤 다시 시작하세요. [McNeel 패키지 안내](https://developer.rhino3d.com/guides/yak/installing-and-managing-packages/)에서 목록 확인과 제거 방법을 볼 수 있습니다. 이전 버전으로 돌아가려면 해당 버전의 .yak 파일명과 체크섬을 사용해 다시 설치하세요.

```powershell
$yak = Join-Path $env:ProgramFiles 'Rhino 8\System\Yak.exe'
& $yak uninstall MantisCAD-Review
& $yak list
```
