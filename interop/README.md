# MantisCAD 선택 호환성 모듈

기본 앱에는 Python, Rhino, OpenCascade가 포함되지 않습니다. 필요한 기능만 별도로 설치합니다. Rhino 자체 설치나 Rhino 라이선스 없이 공식 `rhino3dm`으로 실제 `.3dm` 파일을 읽고 씁니다.

## Windows 10/11 x64

1. `mantis-cad-0.2.0-compat-full-windows-x64.zip`을 풀고 `install-addon.cmd`를 실행합니다. `.3dm`만 필요하면 작은 `compat-3dm` ZIP을 선택합니다.
2. 앱에서 CAD 호환성 창을 다시 열어 감지 상태를 확인합니다.
3. 설치 위치는 `%LOCALAPPDATA%\MantisCAD\compat`입니다. 관리자 권한이나 별도 Python 설치가 필요 없습니다.

휴대용 앱은 ZIP 안의 `compat` 폴더를 `MantisCAD.exe` 옆에 복사해도 됩니다. 삭제하려면 원래 압축을 푼 폴더에서 `uninstall-addon.cmd`를 실행합니다. 수정한 파일과 Grasshopper 같은 다른 모듈은 보존합니다.

## Linux / macOS

Python 3.10 이상과 venv 기능이 필요합니다. Ubuntu는 `python3-venv`, `libgl1`을 설치합니다. 소스 묶음을 푼 폴더에서:

```sh
sh setup.sh                 # .3dm + 정확한 B-rep/STEP
sh setup.sh --backend 3dm   # .3dm만 설치
sh setup.sh --uninstall    # 설치한 모듈 제거
```

기본 설치 위치는 `~/.local/share/mantis-cad/compat`입니다. 시스템 Python 패키지는 변경하지 않습니다. 설치 중 PyPI에서 고정 버전의 바이너리 wheel을 다운로드합니다. 배포판/CPU/Python용 wheel이 없으면 설치는 실패하며 기존 설치는 유지됩니다.

## 지원 범위

- `.3dm`: 점, 선, 폴리라인, 유리 NURBS, 원/호, 메시 미리보기. 원본 개체 속성과 문서 테이블을 보존하고 변경 없는 문서는 원본 바이트 그대로 다시 저장합니다. 미리보기를 만들 수 없는 개체도 원본 형상을 보존하며 경고합니다.
- 실제 OpenCascade B-rep: Box/Sphere/Cylinder, Union/Difference/Intersection, 평면 Trim, 모서리 Fillet, STEP 입출력. Fillet의 빈 edge 목록은 전체 모서리입니다. 치수와 내부 BREP 단위는 mm입니다. 알려진 Rhino 문서 단위는 자동 환산합니다.
- IGES (`.igs`, `.iges`)는 B-rep 솔리드와 면, 편집 가능한 곡선과 점을 교환합니다. 형상은 mm로 환산됩니다.
- Rhino의 평면 B-rep, 자연 경계를 가진 NURBS 면, 닫힌 삼각형 메시를 OpenCascade로 변환할 수 있습니다. 임의의 경계로 잘린 곡면을 정확하게 교환하려면 STEP을 사용합니다. 메시 변환은 세모 면을 유지합니다.
- 구, 전체 원기둥·원뿔·절두원뿔·토러스, 직육면체, 구멍을 포함한 단일 평면, U·V 경계가 직사각형인 비주기 NURBS 단일 면은 편집 가능한 Rhino B-rep으로 저장합니다. 그 밖의 OpenCascade 형상에는 Rhino 메시와 정확한 BREP 원본을 함께 씁니다. Rhino에서 메시가 수정되면 이전 BREP 데이터는 폐기됩니다.
- CAD 도구의 **Insert Surface Knots**에서 직사각형 U·V 경계를 가진 단일 비주기 NURBS 면의 형상을 유지하면서 제어점 행이나 열을 추가할 수 있습니다.
- **Split at Isocurves**는 같은 종류의 면을 지정한 U 또는 V 좌표에서 두 개로 분할합니다. 두 좌표를 함께 지정하면 원래 형상을 유지하는 네 개의 NURBS 면이 생성됩니다.
- **Extend Surface**는 같은 종류의 면에서 선택한 U 또는 V 경계의 바깥쪽에 면을 연장하고 기존 영역의 형상을 유지합니다.
- **Extract Surface Control Points**는 면의 제어점을 원래 좌표 단위의 개별 점으로 복제하고, 그래프에서 U 방향을 가로로 배치합니다. 결과에 U·V 점 개수와 차수가 표시됩니다.
- **Edit Surface Control Point**는 U·V 번호로 지정한 제어점을 월드 X·Y·Z 축이나 곡면의 U·V 접선과 법선 방향으로 mm 단위로 이동합니다. 지정한 제어점의 가중치도 변경할 수 있습니다.
- **Match Surface Boundary**는 움직이는 NURBS 면의 경계를 기준 면에 맞춥니다. 위치, 접선, 곡률 연속성 중에서 선택합니다.
- **Blend Surface Boundaries**는 선택한 두 NURBS 경계 사이에 전이 곡면을 만듭니다. 각 경계의 위치, 접선 또는 곡률 연속성을 따로 지정할 수 있습니다.
- **Fillet Adjacent Surfaces**는 경계 하나를 공유하는 두 B-rep 면을 지정 반경의 접선 곡면으로 연결합니다. 입력을 잘라 하나의 셸로 결합하거나 필렛 면만 만들 수 있습니다.
- **Chamfer Adjacent Surfaces**는 경계를 공유하는 두 B-rep 면 사이를 모따기합니다. 두 면의 모따기 거리를 그래프 순서대로 따로 지정하고, 모따기 면만 만들거나 입력 면을 잘라 결합할 수 있습니다.
- **Connect Planar Surfaces**는 네 직선으로 둘러싸인 두 평면의 선택 경계를 연장하거나 잘라 교선에서 만나게 합니다. 그래프 순서대로 0부터 시작하는 모서리 번호를 지정하며, 결과 면을 하나의 셸로 결합할 수 있습니다.
- **Match Surface Boundary**는 첫 번째 NURBS 면의 U 또는 V 경계 위치를 기준 면의 선택 경계에 맞춥니다. 차수와 매듭을 자동으로 맞추고, 필요한 경우 기준 경계의 진행 방향을 뒤집을 수 있습니다.
- **Match tangency**를 선택하면 맞닿는 경계의 접선 방향을 맞춥니다. **Tangent scale**은 접선의 크기를 조정하며, 편집하는 면의 반대쪽 경계 위치는 유지됩니다.
- **Blend Surface Boundaries**는 두 NURBS 면의 선택 경계에 각각 접하는 새 곡면을 만듭니다. 양쪽 접선의 크기를 따로 조정할 수 있으며 입력 면은 계속 표시됩니다.
- 같은 면에 **Increase Surface Degree**를 실행하면 형상과 매개변수화가 유지됩니다. U 또는 V 차수를 `0`으로 입력하면 해당 방향의 차수를 유지합니다.
- **Refit Surface**는 같은 종류의 면에서 U·V 최대 차수와 mm 단위 허용오차 안에서 제어점 수를 줄입니다. 결과에 제어점 수 변화와 추정 편차가 표시됩니다.
- **Increase Curve Degree**는 곡선의 형상을 유지하면서 차수를 높입니다. 기존 NURBS 곡선의 매개변수 범위도 유지됩니다.
- **Refit Curves**는 지정한 차수와 mm 단위 허용오차로 곡선을 근사해 편집 가능한 비유리 NURBS 곡선을 만들고, 입력 곡선의 닫힘 여부를 유지합니다.
- **Remove Curve Knot**은 NURBS 곡선의 지정한 매개변수에 가장 가까운 내부 매듭을 제거합니다. 허용오차를 넘으면 형상을 변경하지 않습니다.
- **Remove Surface Knots**는 직사각형 U·V 경계를 가진 단일 비주기 NURBS 면에서 허용오차 안의 내부 매듭을 U, V 또는 두 방향에서 제거합니다.
- **Surface Direction**에서 같은 면의 U·V 방향을 반전하거나 맞바꿀 수 있습니다. **Flip normal**은 면의 법선 방향을 반전합니다.
- **Surface from Corners**는 경계를 따라 배치한 세 점이나 네 점으로 평면을 만들고, 네 점이 한 평면에 있지 않으면 쌍선형 NURBS 면을 만듭니다.
- **Control Point Grid**는 행으로 배치한 점을 NURBS 제어점으로 사용합니다. U·V의 제어점 개수와 차수를 각각 지정할 수 있습니다.
- **Surface through Point Grid**는 각 행을 U 방향, 행의 순서를 V 방향으로 사용해 입력한 모든 점을 통과하는 NURBS 면을 만듭니다.
- **Surface from Edge Curves**는 열린 곡선 두 개 사이에 면을 만들거나, 열린 곡선 세 개 또는 네 개가 만든 닫힌 경계를 따라 편집 가능한 NURBS 면을 만듭니다. B-rep의 모서리는 **Duplicate B-rep edges**로 곡선을 만든 뒤 선택할 수 있습니다.
- STEP은 형상을 보존하지만 어셈블리 이름, 색상, 비형상 메타데이터는 가져오지 않습니다. Rhino/Grasshopper 전체 명령이나 플러그인 실행을 제공하지 않습니다. `.gh` 바이너리는 별도 Grasshopper 모듈을 사용합니다.
- 기존 출력 파일은 덮어쓰지 않습니다. JSON 요청/응답은 64 MiB, 개별 입력/출력 CAD 파일은 32 MiB로 제한됩니다. 느리거나 복잡한 작업은 앱에서 취소할 수 있습니다.

## 개발 및 재현

설치용 소스 묶음이 아닌 전체 저장소 체크아웃에서 실행합니다.

```sh
python3 -m venv interop/.venv
interop/.venv/bin/python -m pip install -r interop/requirements-full.txt
interop/.venv/bin/python interop/test_compat.py
python3 interop/build_addon.py --cache /tmp/mantis-addon-wheels --output dist-downloads
```

Windows 묶음은 CPython 3.14.7 embedded runtime, rhino3dm 8.32.1을 포함합니다. full 묶음은 `cadquery-ocp-novtk` 7.9.3.1.1을 추가하며 VTK/CadQuery는 포함하지 않습니다. 다운로드 URL과 SHA256은 `windows-artifacts.lock.json`에 고정되어 있습니다. 각각의 라이선스와 상류 소스 링크는 `licenses/`, Python 런타임 및 wheel의 license 디렉터리에 있습니다.

프로토콜: `python -I compat.py COMMAND`에 JSON 한 개를 표준 입력으로 전달합니다. `capabilities`, `import_3dm`, `export_3dm`, `brep`, `import_step`, `export_step`을 지원하며 표준 출력은 JSON만 반환합니다. 오류는 비정상 종료 코드와 표준 오류로 전달합니다. `export_*`의 `overwrite: true`를 명시한 경우에만 기존 파일을 교체합니다.
