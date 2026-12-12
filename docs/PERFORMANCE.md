# Windows 설치판 출시 검사

## 프리뷰 설치 파일 크기

기준 커밋 `3282008`과 파사드 프리뷰를 같은 Rust release 설정과 MinGW·NSIS로 교차 빌드했습니다. Windows x64 기본 설치 파일은 3,899,735바이트에서 3,971,570바이트(3.79 MiB)로 증가해 8 MiB 목표를 충족했습니다. 시작 시간·메모리·입력 지연은 아래 Windows 실기 검사에서 별도로 측정합니다.

| 파일 | 최신 프리뷰 SHA-256 |
| --- | --- |
| Windows x64 설치 파일 | `fe608486828f35d61fefb482b4c564edd25b314d4e7d4c979d9ecfd356d66a4c` |
| Windows x64 휴대용 ZIP의 `MantisCAD.exe` | `ee33435b109a392b532f214c52f9e0493a9944b37ce29fdda5527b618afd3223` |

Wine 11에서 경로에 공백이 있는 폴더에 이전 프리뷰를 설치하고 최신 빌드로 업그레이드했습니다. 설치된 실행 파일의 해시가 휴대용 ZIP의 실행 파일과 일치했고, 밝은 테마에서 도구 모음이 표시됐습니다. 제거 후 프로그램과 등록 항목이 사라지고 테스트용 사용자 파일은 남았습니다.

## 로컬 성능 예비 측정

Ubuntu 24.04, Core i3-3240T, Xvfb 1400×900, Mesa llvmpipe에서 최신 DEB의 실행 파일을 측정했습니다. DEB 크기는 4,379,148바이트(4.18 MiB)였고, 같은 실행 파일을 담은 휴대용 TAR의 설치·업그레이드·제거 검사도 통과했습니다. 빈 문서를 열고 명령창이 표시되기까지 5회 중 최장 748.24 ms였습니다. 40층·100베이 입면에서 99↔100을 40번 입력하고 24×24 픽셀 영역이 기준 화면과 일치하기까지의 p95는 두 차례에 각각 96.73 ms와 77.15 ms였습니다. 각 회차의 100베이 화면에서 20개 표본을 읽었고 최대 RSS는 123.56 MiB였습니다. 입력에는 XTest, 화면 비교에는 X11 캡처를 사용했습니다. Windows 실기 성능은 아래의 Windows 절차에서 판정합니다.

## 성능 측정

Windows 11, 내장 GPU, 메모리 8 GiB, SSD를 갖춘 실제 기기에서 기본 설치판을 실행합니다. 사용한 CPU, GPU와 드라이버, 화면 해상도·배율·주사율, Windows 빌드와 앱 버전을 기록합니다. 별도의 테스트용 Windows 계정에서 기본 제공 Windows PowerShell 5.1을 열고 설치판의 실제 경로를 지정합니다.

Windows 패키징 작업은 `packaging/smoke_windows.ps1`로 설치·재설치·제거를 검사하고 JSON 결과를 빌드 산출물에 저장합니다. 설치된 실행 파일 해시를 같은 빌드의 ZIP과 대조하고, 업데이트와 제거 후 사용자 파일이 남는지 확인합니다.

```powershell
$exe = "$env:LOCALAPPDATA\Programs\MantisCAD\MantisCAD.exe"
$setup = "C:\Downloads\replace-with-release-setup.exe"
.\packaging\measure_windows.ps1 -Mode Startup -Executable $exe -Installer $setup > startup.json
.\packaging\measure_windows.ps1 -Mode Model -Executable $exe -Installer $setup > model.json
$portable = "C:\Downloads\replace-with-matching-windows-x86_64.zip"
python packaging/check_windows_metrics.py $setup $portable startup.json model.json
```

두 측정 모드는 exe와 설치 파일의 SHA-256, 원시 표본, 합격 여부를 JSON으로 출력합니다. Python 검증기는 실제 설치 파일과 휴대용 ZIP의 실행 파일을 두 측정 결과에 대조한 뒤 원시 표본으로 기준을 다시 계산합니다. 기기 정보와 측정 조건은 시험 기록에서 확인합니다. 종료 코드 0은 합격, 1은 기준 초과 또는 검사 실패입니다. 측정 스크립트는 실행한 테스트 창에 키 입력과 클릭을 보내므로 진행 중에는 다른 창으로 전환하거나 마우스를 움직이지 않습니다. 화면 캡처와 메모리 조회는 외부 측정 프로세스에서 수행합니다.

| 항목 | 측정 방법 | 합격 기준 |
| --- | --- | --- |
| 설치 파일 크기 | 기본 설치 파일의 실제 바이트 수 | 8 MiB 이하 |
| 시작 후 편집 가능 시간 | 빈 Model을 연 뒤 Ctrl+K로 명령창을 열고 정적인 제목 글자에 포인터를 놓고 F8로 보정합니다. 새 프로세스를 5회 시작해 포커스를 얻은 앱이 Ctrl+K에 반응하여 같은 제목을 그릴 때까지 측정합니다. OS 파일 캐시는 유지됩니다. | 5회 모두 2,000 ms 이하 |
| 40층·100모듈 메모리 | 18,000 mm 기준선과 층고 3,000 mm로 모델을 한 개 만든 뒤 화면에 맞춥니다. Model 패널에서 층수 40과 모듈 수 100을 확인합니다. 스크립트는 100모듈 형상이 표시된 직후 프로세스 작업 집합을 20번 읽습니다. | 20개 표본의 최댓값 250 MiB 이하 |
| 슬라이더 반응 시간 | 베이 사이가 구분될 만큼 확대하고, Bays 슬라이더 옆 숫자와 모듈 수에 따라 위치가 바뀌는 안쪽 수직선을 차례로 F8로 지정합니다. 스크립트가 99와 100을 40회 번갈아 입력하고 입력 시작부터 24×24 픽셀 영역이 해당 형상과 일치할 때까지 측정합니다. | 정렬된 40개 중 38번째 값이 100 ms 이하 |

화면 보정은 창, 카메라, 디스플레이 설정을 고정한 채 수행합니다. 샘플 영역에는 커서, 패널, 시간에 따라 변하는 텍스트가 들어가지 않게 합니다. 제목이 보정 위치에 나타나지 않거나 두 모듈 수의 형상 픽셀이 구분되지 않으면 스크립트가 진단과 함께 종료합니다. 시작 측정에는 키 처리와 그 결과의 표시까지, 편집 측정에는 화면 합성·캡처까지 포함됩니다. 결과는 로컬 데스크톱에서 사용자가 관측할 수 있는 변화의 상한입니다.

## Rhino 8과 Grasshopper에서 실제로 열기

1. Mantis에서 (0, 0)부터 (18,000, 0)까지 기준선을 그리고 4층, 층고 3,000 mm, 6모듈로 입면을 만듭니다. 모듈 수를 9로 바꿔 간격 2,000 mm를 확인하고 편집용 GHX를 내보냅니다.
2. Rhino 8에서 단위 mm, 절대 공차 0.01 mm인 빈 문서를 열고 Grasshopper에서 해당 GHX를 엽니다. Rhino의 서비스 릴리스와 Grasshopper 버전을 기록합니다. 누락된 객체나 계산 오류가 없는지 확인합니다. `Floor lines`와 `Bay lines`를 Bake해 `facade-4.3dm`으로 저장합니다.
3. Rhino 모델에서 위 단계에서 만든 선을 모두 지운 뒤 Grasshopper에서 `Floors` 슬라이더를 5로 바꿉니다. `Floor lines`와 `Bay lines`를 다시 Bake해 `facade-5.3dm`으로 저장하고, GH 정의도 별도 GHX로 저장합니다.
4. 깨끗한 Mantis 프로젝트로 그 GHX를 다시 가져옵니다. 같은 모듈 간격과 층수, 형상을 확인합니다. 릴리스 검사 저장소에서 아래 명령으로 실제로 반환된 파일의 모든 선 양 끝점을 0.01 mm 허용오차로 대조합니다.

```powershell
python -m pip install -r interop/requirements-3dm.txt
python interop/grasshopper/check_facade_bake.py C:\test\facade-4.3dm --floors 4
python interop/grasshopper/check_facade_bake.py C:\test\facade-5.3dm --floors 5
$env:MANTIS_RHINO8_RETURN = "C:\test\saved-in-rhino8.ghx"
cargo test --locked -p mantis-app verify_rhino8_saved_facade -- --ignored
```

4층 모델의 기대값은 수평선 5개와 수직선 10개이며, 5층 모델은 수평선 6개와 수직선 10개입니다. 3DM 검사는 각 끝점의 오차와 파일 SHA-256을 출력합니다. 원본과 반환된 GHX, 두 3DM 파일, 자동 대조 출력을 함께 보관합니다. 기본 테스트는 Mantis 변환기를 사용하고 선택형 GH_IO 검사는 바이너리 아카이브를 재인코딩합니다. 실제 Rhino 계산 결과는 두 Bake 파일로 확인합니다.

Wine 11의 Windows 설치판에서 4층·9베이 GHX와 영수증을 내보내고, 저장된 `.mantis` 이력으로 서명 리비전과 GHX 바이트를 대조했습니다. GHX의 한 바이트를 바꾼 복사본은 검증에 실패했습니다. 층수를 5로 바꾼 별도 GHX는 McNeel GH_IO로 `.gh`와 `.ghx`를 차례로 저장한 후 빈 작업공간에 가져왔습니다. 9베이와 2,000 mm 간격이 유지됐고, Mantis에서 16개 선의 양 끝점이 0.01 mm 허용오차를 통과했습니다. Rhino에서 계산하고 Bake하는 단계는 별도 검증 항목입니다.

Wine 11에서 Windows 파일 선택창으로 공백과 한글이 포함된 경로의 5층 GHX를 골라 가져왔습니다. 선택창을 취소하면 현재 모델이 유지됐고, 가져온 23개 노드는 한 번의 실행 취소로 모두 제거됐습니다. 파일을 고른 뒤 경로를 직접 수정해 다른 GHX를 가져오는 경우도 확인했습니다.

## 첫 사용자 과업

Rhino 또는 Grasshopper를 사용하는 설계자 5명에게 빈 Model을 열어 주고 다음 과업을 전달합니다.

> 폭 18 m, 층고 3 m인 4층 입면을 6베이로 만든 뒤 9베이로 변경해 주세요. 편집할 수 있는 GHX와 서명된 리비전 영수증을 저장해 주세요.

관찰자는 참가자를 P1–P5로 기록하고 과업을 전달한 시점부터 시간을 잽니다. 각 참가자의 소요 시간, 완료한 단계, 도움을 받은 단계, 제출 파일을 남깁니다. 4층·9베이 형상과 GHX·영수증을 확인하고, 도움 없이 10분 이내에 완료한 사람이 4명 이상이면 통과합니다. 오래 걸린 단계는 기능 추가 전에 동선 개선 대상으로 기록합니다.

## 브라우저 저장과 버전 증명

Chromium 회귀 검사는 편집 후 새로고침하고, `Ctrl+S`로 저장한 `.mantis`를 `Ctrl+O`로 다시 엽니다. 별도 작업공간에 체인의 최신 블록 해시, 저장 전 편집, 복구 목록이 동일하게 남는지 확인합니다. 전체 검사에서 저장 실패 네 가지를 복구하고 편집 기록 67건이 보존됐습니다. 최신 Trunk 최적화 빌드의 파일 왕복 재검사에서는 편집 기록 39건이 보존됐습니다. 배포용 WebAssembly 파일은 4.69 MiB입니다. 새 작업공간 두 곳에서 파사드 입력 순서가 층수, 층고, 베이 수로 유지되고, 세 번째 입력값을 9로 바꾸면 새로고침 후에도 지정한 베이 수가 남는 것을 확인했습니다.

OpenTimestamps 검사는 로컬 캘린더에서 제출·재시도와 GHX 변조 감지를 확인했습니다. 공개 참조 증명은 두 블록 탐색기에서 동일하게 조회한 Bitcoin 블록 358391의 헤더를 사용해 별도로 검증했습니다. 파사드 영수증의 공개 확인에는 그 영수증으로 발급한 증명과 Bitcoin 검증 결과가 필요합니다. [OpenTimestamps 공개 예제](https://github.com/opentimestamps/opentimestamps-client/blob/master/examples/hello-world.txt.ots)
