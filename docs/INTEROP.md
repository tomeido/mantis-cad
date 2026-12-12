# Rhino·Grasshopper 호환과 고급 연산

Rhino 안에서 두 설계안을 비교하려면 [MantisCAD Review 설치 안내](RHINO_REVIEW.md)를 참고하세요.
Windows용 Rhino 8.21 이상에서 패널과 Grasshopper 캡처 컴포넌트를 함께 설치합니다.
아래 호환팩은 MantisCAD에서 CAD 파일을 읽고 쓰는 별도 도구입니다.

MantisCAD에서는 **CAD…** 창에서 Rhino `.3dm`, Grasshopper `.ghx`·`.gh`,
STEP `.step`·`.stp` 파일을 가져오고 내보낼 수 있습니다. 지원 범위는 아래와
같으며 Rhino·Grasshopper 전체를 대체하는 호환성은 아닙니다.

## 기본 앱과 선택형 호환팩

| 기능 | 필요한 구성 |
| --- | --- |
| GHX 정의 가져오기·내보내기 | 기본 앱 |
| 메시 Boolean Union/Difference/Intersection, 평면 Trim/Split | 기본 앱 |
| `.3dm` 읽기·쓰기 | CAD 호환팩의 rhino3dm |
| 정확한 B-rep Boolean·Trim·Fillet·Chamfer, STEP 읽기·쓰기 | CAD 호환팩의 OpenCascade |
| 바이너리 `.gh` 읽기·쓰기 | GH 아카이브 호환팩의 공식 GH_IO |

기본 앱은 Rust 네이티브 프로그램을 유지합니다. 호환팩은 별도 프로세스로
실행되므로 평소에는 Python·OpenCascade·.NET 런타임을 앱에 적재하지 않습니다.
Rhino 설치나 Rhino 서버 연결 없이 사용합니다.

설치한 MantisCAD와 같은 버전의 호환팩을 릴리스 목록에서 받으세요. 아래 파일명의
`VERSION`에는 실제 앱 버전이 들어갑니다. Windows에서는 ZIP을 풀고 설치
스크립트를 실행하세요. 호환팩 설치 후 **CAD…** 창을 다시 열면 자동으로 감지합니다.
[GitHub Releases](https://github.com/tomeido/mantis-cad/releases)

| 다운로드 파일 | 설치 방법 |
| --- | --- |
| `mantis-cad-VERSION-compat-full-windows-x64.zip` | `install-addon.cmd` 실행: 3DM·STEP·B-rep 전체 |
| `mantis-cad-VERSION-compat-3dm-windows-x64.zip` | `install-addon.cmd` 실행: 3DM만 필요할 때 선택 |
| `mantis-cad-VERSION-grasshopper-windows-x86_64.zip` | `install.cmd` 실행: 바이너리 GH 추가 |

Linux CAD 호환팩은 `mantis-cad-VERSION-compat-linux-macos-setup.tar.gz`를 풀고
`sh setup.sh`를 실행합니다. 설치할 때 인터넷에서 고정 버전의 라이브러리를
받으며 Python 3.10 이상과 venv, `libgl1`이 필요합니다. GH 호환팩은
`mantis-cad-VERSION-grasshopper-linux-x86_64.tar.gz`의 `./install.sh`로 설치합니다.
각 묶음에는 제거 방법과 라이선스가 포함되어 있습니다.

## 파일 가져오기와 저장

1. **CAD… → Import → Choose file…**에서 파일을 고르고 **Import file**을 누릅니다.
   경로를 붙여넣거나 파일을 앱 창으로 끌어 놓을 수도 있습니다.
2. 기존 작업에 형상 또는 노드를 추가합니다. 한 번의 실행 취소로 가져온
   항목 전체를 제거할 수 있습니다. 지원하지 않는 항목은 창의 진단에 표시됩니다.
3. **Export**에서 새 파일 경로와 확장자를 입력하고 **Export file**을 누릅니다.
   기존 파일을 덮어쓰지 않으므로 저장할 때는 새 이름을 사용하세요.
4. `.3dm`·STEP·IGES는 선택한 형상만 저장하거나, **Selected geometry only**를
   해제해 미리보기가 켜진 형상들을 저장합니다. GHX·GH는 그래프를 저장합니다.

프로젝트 자체는 기존 `.mantis` 형식으로 보관할 수 있습니다. 호환팩으로 만든
B-rep의 원본 데이터도 프로젝트에 함께 저장되므로 호환팩 없이 미리보기를
열 수 있고, 호환팩을 연결하면 후속 B-rep 연산을 수행할 수 있습니다.

## Rhino `.3dm`

McNeel 공식 [rhino3dm](https://github.com/mcneel/rhino3dm)을 사용해 실제 3DM
파일을 읽고 씁니다. 지원하는 점·곡선·메시를 편집 가능한 그래프의 CAD Geometry
노드로 가져오고, 원본 형상과 이름·레이어·속성을 함께 보관합니다.

가져온 레이어는 **Layers** 메뉴에서 확인하고 표시 상태와 색상을 조정할 수
있습니다. 하위 레이어는 `Assembly::Fasteners`처럼 경로로 표시되며, 가져올 때
상위 레이어에서 상속한 숨김 상태가 반영됩니다. 기존 레이어와 이름은 같지만
스타일이 다르면 새 이름을 붙여 가져옵니다. 원본을 수정하지 않고 전체를 다시
저장할 때는 Rhino의 레이어 이름과 문서 바이트를 유지합니다.

`Join`으로 만든 복합 곡선은 3DM의 PolyCurve로 전달됩니다. 구성 선과 유리 곡선의
형상은 유지되며, 가져온 복합 곡선은 `Explode`로 구성 요소를 분리할 수 있습니다.

가져온 Rhino B-rep를 수정하지 않고 다시 내보내면 원본 형상을 유지합니다.
CAD 호환팩은 렌더 메시가 없는 구·원기둥과 기본 경계를 쓰는 NURBS 곡면을
원래의 제어점과 가중치로 복원합니다. 복원된 곡면은 B-rep 연산과 STEP
내보내기에 사용할 수 있습니다. 곡면 내부에 별도로 잘라낸 경계가 있는 모델을
정밀 편집하려면 STEP으로 가져오세요.
미리보기 메시가 없는 지원 외 형상은 원본을 보존하고 진단을 표시합니다.
원본 문서는 공유 메타데이터 패널에 한 번만 보관해 블록 정의와 재질 등도
유지합니다. 가져온 전체 객체가 그대로라면 원본 문서 바이트를 재사용합니다.
편집·부분 저장은 원본 문서의 정의 테이블을 바탕으로 객체 목록을 갱신합니다.
가져온 Rhino 블록은 뷰포트에서 하나의 배치로 선택할 수 있습니다. 중첩된
블록도 각 배치의 이동, 회전, 배율을 반영해 표시합니다. 전체 또는 선택한
배치를 다시 `.3dm`으로 내보내면 Rhino 블록 참조와 정의가 유지됩니다.
MantisCAD에서 레이어를 지정한 형상은 3DM에도 해당 레이어와 색상, 표시 상태로
저장됩니다. `Build::Fixtures` 같은 이름은 상위 레이어와 하위 레이어로 저장됩니다.
공유 CAD 문서 패널을 지우면 단위·정의 정보를 잃지 않도록 원본 내보내기를
거절하므로 패널을 유지하거나 실행 취소로 복원하세요.
서로 다른 원본 문서의 선택 항목을 함께 내보내는 경우 단위·블록·재질의 잘못된
결합을 막기 위해 저장을 거절합니다. 원본별로 내보내세요.

일반 Move·Rotate·Scale 및 메시 노드의 출력은 계산된 점·곡선·메시입니다.
그 출력에 이전 B-rep 원본을 붙여 잘못 저장하지 않습니다. 정확한 B-rep 작업에는
**Solids & fillets**에서 생성한 형상과 지원되는 3DM·STEP 원본을 사용하세요.

OpenCascade로 만든 직육면체는 방향이 바뀌어도 편집 가능한 Rhino B-rep으로 `.3dm`에
저장됩니다. 구, 원기둥, 원뿔, 절두원뿔과 토러스도 둘레 전체가 유지되면 해당 축 방향과
끝막기를 보존한 Rhino B-rep으로 저장됩니다.
복잡하게 잘린 B-rep은 `.3dm`에 미리보기 메시와 OpenCascade 원본을 함께 저장합니다.
다른 CAD에서 그 곡면을 정밀하게 편집하려면 STEP으로 내보내세요.

## Grasshopper `.ghx`와 `.gh`

GHX는 XML 아카이브를 직접 해석하고, GH는 공식
[GH_IO](https://developer.rhino3d.com/api/grasshopper/html/T_GH_IO_Serialization_GH_Archive.htm)
아카이브 변환기를 거칩니다. XML의 확장자만 `.gh`로 바꾸는 방식이 아닙니다.

지원하는 기본 컴포넌트의 GUID, 슬라이더 값, 노드 위치와 연결을 변환합니다.
MantisCAD의 더 큰 입력 위젯이 겹치지 않도록 위치의 상대적 순서를 유지하며
간격을 넓힙니다.
이름이 같아도 동작이 다른 컴포넌트를 임의로 연결하지 않습니다. 지원하지 않는
플러그인·컴포넌트·데이터 구조는 진단으로 보고하고, 내보내기에서 표현할 수
없는 노드가 있으면 저장을 거절합니다.

스크립트 컴포넌트의 코드를 실행하지 않습니다. Rhino 문서에 대한 외부 형상
참조와 전체 Data Tree·Graft·Flatten 동작, 임의의 Grasshopper 플러그인은
자동 복원하지 않습니다. 가져온 결과의 진단과 연결을 확인한 뒤 사용하세요.

현재 GUID와 포트 배치를 확인한 연산 컴포넌트는 다음 18개입니다.

| 분류 | 지원하는 Grasshopper 컴포넌트 |
| --- | --- |
| 좌표·벡터 | Construct Point, Vector XYZ, Unit X, Unit Y, Unit Z |
| 곡선 | Line, Circle, PolyLine, Nurbs Curve, Divide Curve |
| 변환·측정 | Move, Distance |
| 수·목록 | Series, Addition, Multiplication, Merge, List Length, List Item |

추가로 Number Slider(실수·정수), Boolean Toggle, 연결 없는 Panel 텍스트,
저장된 숫자·불리언·문자열 목록, 점·평면 데이터를 읽습니다. 목록은 단일 `{0}`
가지이며 최대 10,000개입니다. 소스가 연결된 형식 변환용 Number·Integer·Text
등의 파라미터는 자동 형변환을 재현하지 못하므로 진단 후 제외합니다.
내보내는 저장 목록은 한 목록 안에서 같은 자료형을 사용해야 합니다.

Vector XYZ·Nurbs Curve·Divide Curve·Move는 첫 번째 결과 출력만 연결할 수
있습니다. 나머지 출력에 의존하는 노드는 진단 후 제외합니다. 주기적 NURBS,
Divide Curve의 Kinks 옵션, 추가 가변 입력은 지원하지 않습니다. NURBS의
등간격 분할은 곡선을 평가해 호 길이를 수치적으로 근사합니다.

Series 개수, Divide Curve 분할 수, NURBS 차수, List Item 인덱스에 실수
소스가 연결되면 정수 변환 차이를 알리는 진단이 표시됩니다. Grasshopper는
정수 입력을 반올림하지만 MantisCAD의 개수·인덱스 변환은 다를 수 있습니다.
두 프로그램의 결과를 맞추려면 이 입력에는 정수 슬라이더 또는 저장된 정수
목록을 사용하세요. 이 제한은 GHX·GH 내보내기에도 적용됩니다.

## 정확한 B-rep 연산

**CAD… → Solids & fillets**에서 OpenCascade 기반 연산을 사용합니다.
이 창의 크기·반지름·좌표는 밀리미터입니다. 지원하는 Rhino 단위 정보가 있으면
입력 형상을 밀리미터로 변환하고 진단에 표시합니다. STEP도 밀리미터로 정규화합니다.

- **B-rep Box / Sphere / Cylinder:** 크기·반지름·높이·원점을 지정합니다.
- **B-rep Cone**은 원점, 축, 높이, 밑면과 윗면의 반지름으로 원뿔 또는 절두원뿔을
  만듭니다. 윗면 반지름을 0으로 두면 꼭짓점이 생기며, **Cap cone ends**로
  열린 면과 솔리드 중에서 선택합니다.
  [Rhino Cone](https://docs.mcneel.com/rhino/8/help/en-us/commands/cone.htm),
  [Rhino TruncatedCone](https://docs.mcneel.com/rhino/8/help/en-us/commands/truncatedcone.htm)
- **B-rep Torus**는 중심과 축, 중심선 반지름과 관 단면 반지름으로 토러스를 만듭니다.
  [Rhino Torus 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/torus.htm)
- **Transform B-reps**는 정확한 B-rep을 이동하거나 지정한 축으로 회전하고,
  기준점을 중심으로 세계 X·Y·Z 방향의 배율을 지정합니다. **Keep original visible**에서
  원본 표시 여부를 선택합니다.
  [Rhino Move](https://docs.mcneel.com/rhino/8/help/en-us/commands/move.htm),
  [Rhino Rotate3D](https://docs.mcneel.com/rhino/8/help/en-us/commands/rotate3d.htm),
  [Rhino Scale](https://docs.mcneel.com/rhino/8/help/en-us/commands/scale.htm)
- **Measure B-reps**는 B-rep과 닫힌 평면 곡선의 면적·면적 중심, 닫힌 솔리드의
  부피·부피 중심을 표시합니다. 여러 개를 선택하면 합계와 각 형상의 수치를 볼 수
  있으며, **Add point**에서 선택 전체의 면적 중심이나 부피 중심에 점을 만들 수 있습니다.
  [Rhino Area](https://docs.mcneel.com/rhino/8/help/en-us/commands/area.htm),
  [Rhino Volume](https://docs.mcneel.com/rhino/8/help/en-us/commands/volume.htm),
  [Rhino AreaCentroid](https://docs.mcneel.com/rhino/8/help/en-us/commands/areacentroid.htm),
  [Rhino VolumeCentroid](https://docs.mcneel.com/rhino/8/help/en-us/commands/volumecentroid.htm)
- **Boolean Union / Difference / Intersection:** 그래프에서 대상 형상을
  선택합니다. Difference는 위쪽, 같은 높이에서는 왼쪽 노드를 본체로 삼습니다.
- **Trim with plane:** 평면 원점과 법선, 보존할 쪽을 지정합니다.
- **Split solid with plane**은 평면의 원점과 법선으로 닫힌 B-rep를 자르고
  양쪽의 조각을 각각 선택할 수 있는 독립적인 솔리드로 만듭니다.
  [Rhino Split 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/split.htm)
- **Boolean Split**은 닫힌 절단 솔리드를 사용해 대상 B-rep를 독립적인 솔리드 조각으로
  나눕니다. 선택한 솔리드를 그래프에서 위쪽, 같은 높이에서는 왼쪽부터 정렬해
  첫 번째 솔리드를 대상으로 사용합니다.
  **Keep input visible**로 대상과 절단 솔리드의 표시를 유지합니다.
  [Rhino BooleanSplit 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/booleansplit.htm)
- **Join B-rep surfaces**는 선택한 열린 곡면의 경계가 공차 이내에서 만나면 같은
  폴리서피스로 연결합니다. 경계가 모두 닫히면 솔리드가 됩니다. 떨어진 곡면은
  개별 결과로 유지하며 **Keep input visible**로 원본 표시를 제어합니다.
  [Rhino Join 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/join.htm)
- **B-rep Loft**는 그래프에서 위쪽, 같은 높이에서는 왼쪽부터 선택한 단면을 연결해
  B-rep 곡면을 만듭니다. 시작이나 끝에 점을 두어 끝을 가늘게 만들 수 있습니다.
  **Straight sections**는 단면 사이를 직선으로 연결하며, 닫힌 단면에는
  **Create capped solid**로 끝을 막을 수 있습니다.
  [Rhino Loft 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/loft.htm)
- **B-rep Extrude curve**는 지정한 방향과 거리만큼 곡선을 직선으로 돌출합니다.
  **Both sides**는 입력 곡선을 기준으로 양쪽에 같은 거리만큼 돌출하고,
  **Cap closed planar profiles**는 닫힌 평면 단면으로부터 솔리드를 만듭니다.
  [Rhino ExtrudeCrv 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/extrudecrv.htm)
- **B-rep Revolve**는 지정한 축과 시작·회전 각도로 곡선을 회전시켜 B-rep 곡면을
  만듭니다. 회전 각도를 음수로 입력하면 반대 방향으로 회전하며, 닫힌 평면 단면은
  솔리드로 만들 수 있습니다.
  [Rhino Revolve 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/revolve.htm)
- **B-rep Sweep 1 Rail**은 선택한 첫 곡선을 레일로 삼고 나머지 단면을 그래프 순서대로
  연결합니다. 모서리 연결 방식, 단면 방향을 제어하는 고정 축, 닫힌 단면의 끝막기를
  지정할 수 있습니다.
  [Rhino Sweep1 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/sweep1.htm)
- **B-rep Sweep 2 Rails**는 그래프에서 앞에 있는 두 열린 곡선을 레일로 삼고,
  나머지 단면을 레일을 따라 연결합니다. 각 단면의 양 끝은 두 레일에 닿아야
  합니다. 레일 끝에 단면이 없으면 가장 가까운 단면을 그 위치의 방향과 폭에 맞춥니다.
  [Rhino Sweep2 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/sweep2.htm)
- **B-rep Pipe**는 선택한 레일 곡선마다 원형 단면을 따라 관을 만듭니다.
  열린 레일에는 시작·끝 반지름과 평면 끝막기를 지정할 수 있고, 닫힌 레일은
  일정 반지름으로 연결합니다. **Corners**에서 꺾인 레일의 모서리 연결 방식을 고릅니다.
  [Rhino Pipe 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/pipe.htm)
- **B-rep Planar Surface**는 한 평면의 닫힌 곡선들을 정확한 경계로 사용해
  면을 만듭니다. 안에 완전히 포함된 곡선은 구멍을 만들고, 일부만 겹치는
  곡선은 각각의 면을 만듭니다.
  [Rhino PlanarSrf 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/planarsrf.htm)
- **Cap Planar Holes**는 선택한 B-rep의 닫힌 평면 경계에 면을 붙입니다.
  관의 안쪽 구멍은 유지하며, 경계가 모두 닫힌 셸은 솔리드가 됩니다.
  **Boundary tolerance**로 경계를 연결하는 공차를 조절합니다.
  [Rhino Cap 공식 도움말](https://docs.mcneel.com/rhino/mac/help/en-us/commands/cap.htm)
- **Duplicate B-rep edges**는 선택한 B-rep의 모서리를 편집 가능한 곡선으로 복제합니다.
  0부터 시작하는 모서리 번호를 비우면 모든 모서리를 복제합니다.
  [Rhino DupEdge 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/dupedge.htm)
- **Duplicate B-rep borders**는 선택한 열린 B-rep의 바깥 경계와 구멍의 경계를
  편집 가능한 곡선으로 복제합니다. 경계에 간격이 있으면 모서리 곡선을 개별적으로
  유지합니다.
  [Rhino DupBorder 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/dupborder.htm)
- **Project onto B-reps**는 선택한 점과 곡선을 작업 평면의 Z 방향을 따라
  대상 B-rep에 투영합니다. **Use custom direction**으로 투영 방향을 지정할 수
  있습니다. 같은 방향선이 여러 면과 만나면 각 교차 위치에 결과를 만듭니다.
  [Rhino Project 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/project.htm)
- **Pull onto B-rep face**는 점을 대상 면에서 가장 가까운 위치로 옮기고,
  곡선을 면의 법선 방향으로 투영합니다. 면이 여러 개면 0부터 시작하는 면 번호를
  지정합니다. **Curve fit tolerance**로 곡선 근사 공차를 조절할 수 있습니다.
  [Rhino Pull 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/pull.htm)
- **Extract B-rep isocurves**는 지정한 면의 U·V 방향 등매개곡선을 복제합니다.
  반대쪽 매개변수를 0부터 1 사이에서 정해 위치를 선택합니다. **Ignore trims**를
  켜면 구멍과 잘린 경계를 건너며, 기본값은 면 안의 구간만 추출합니다.
  [Rhino ExtractIsocurve 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/extractisocurve.htm)
- **Split surface with curves**는 작업 평면의 Z 방향이나 지정한 방향으로
  절단 곡선을 투영해 열린 B-rep 곡면을 개별 조각으로 나눕니다. 접힌
  폴리서피스의 절단선 바깥에서 이어지는 면은 같은 조각으로 유지됩니다.
  [Rhino Split 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/split.htm)
- **B-rep Untrim Holes**는 지정한 면의 안쪽 트림으로 생긴 구멍을 없애고 독립된 면을
  만듭니다. 구멍 번호를 비우면 모두 제거하며, **Keep removed trim curves**를 켜면
  제거한 경계를 편집 가능한 곡선으로 복제합니다.
  [Rhino Untrim Holes 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/trim.htm#UntrimHoles)
- **Extract B-rep Surfaces**는 지정한 면을 개별 B-rep으로 복제합니다.
  **Copy faces**를 끄면 해당 면을 분리하고 서로 이어진 나머지 면들을 유지합니다.
  면 번호를 비우면 모든 면을 추출합니다.
  [Rhino ExtractSrf 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/extractsrf.htm)
- **B-rep Make2D**는 작업 평면이나 위·정면·오른쪽 보기에서 보이는 모서리와
  윤곽을 세계 XY 평면의 편집 가능한 곡선으로 만듭니다. 숨은 선은 별도
  레이어에 표시할 수 있으며 접선 모서리를 포함하는 옵션도 있습니다.
  [Rhino Make2D 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/make2d.htm)
- **B-rep Section**은 지정한 평면과 만나는 단면 곡선과 접점을 만듭니다.
  **B-rep Contour**는 같은 평면을 법선 방향으로 일정한 간격만큼 이동하며
  단면을 연속해서 만듭니다.
  [Rhino Contour·Section 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/section.htm)
- **B-rep Intersect**는 선택한 곡선과 B-rep을 쌍으로 비교해 교차점과 편집 가능한
  교차 곡선을 만듭니다. 결과 이름으로 교차한 두 입력을 확인할 수 있습니다.
  [Rhino Intersect 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/intersect.htm)
- **Fillet edges:** 반지름과 0부터 시작하는 모서리 번호를 입력합니다.
- **Chamfer edges**는 지정한 모서리의 양쪽 면을 같은 거리만큼 깎습니다.
  거리 단위는 mm이며 모서리 번호를 비워 두면 전체에 적용합니다.
  [Rhino ChamferEdge 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/chamferedge.htm)
  모서리 번호를 비워 두면 전체 모서리에 적용합니다.
- **Offset surface**는 선택한 B-rep의 면을 법선 방향으로 지정 거리만큼 이동합니다.
  음수 거리는 반대 방향으로 이동합니다. 바깥 모서리를 둥글게 연결하고 공차를
  조절할 수 있습니다. **Keep input visible**이 켜져 있으면 원본도 함께 표시합니다.
  **Create solid**는 열린 면의 경계에 옆면을 붙여 두께가 있는 솔리드를 만듭니다.
  닫힌 입력에서는 원래 외피와 오프셋 외피 사이의 재료를 솔리드로 만듭니다.
  [Rhino OffsetSrf 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/offsetsrf.htm)
- **Shell solid**는 닫힌 B-rep 하나에서 지정한 면을 열고, 입력한 벽 두께만큼
  안으로 오프셋한 외피를 만듭니다. 제거할 면은 0부터 시작하는 번호로 지정합니다.
  [Rhino Shell 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/offsetsrf.htm#Shell)

연산 결과는 독립 형상으로 추가됩니다. 입력을 숨긴 연산은 실행 취소로
원본 미리보기를 복원할 수 있습니다. 입력 슬라이더를
나중에 바꾸더라도 이미 생성한 독립 B-rep 결과를 자동으로 다시 계산하지는
않습니다. 실시간 연결 계산에는 아래 메시 노드를 사용할 수 있습니다.

삼각형 메시를 입력하면 평면 면들로 이루어진 B-rep로 변환됩니다. 원래의
매끄러운 NURBS 곡면을 역으로 복원하지 않습니다. Rhino의 임의 곡면 B-rep와
OpenCascade 사이의 완전한 변환도 지원하지 않습니다. 연산할 수 없는 입력과
실패한 필렛은 오류로 보고하고 기존 형상을 유지합니다.

## 기본 앱의 메시 연산

**Ctrl+K** 명령창 또는 그래프 추가 메뉴에서 사용합니다.

| 명령 | 입력과 결과 |
| --- | --- |
| `MeshBooleanUnion` | 선택한 두 닫힌 메시의 합집합 |
| `MeshBooleanDifference` | 위/왼쪽 메시에서 아래/오른쪽 메시 빼기 |
| `MeshBooleanIntersection` | 선택한 두 닫힌 메시의 공통 부피 |
| `MeshBooleanSplit` | 절단 메시의 외부와 내부에 해당하는 대상 부피를 각각 출력 |
| `MeshTrimPlane 0 0 5 0 0 1` | Z=5 평면의 음수 쪽 보존, 절단면 닫기 |
| `MeshTrimPlane 0 0 5 0 0 1 1` | 같은 평면의 양수 쪽 보존 |
| `MeshSplitPlane 0 0 5 0 0 1` | 평면 양쪽의 닫힌 메시를 두 출력으로 분리 |

평면 인자는 `원점 x y z, 법선 x y z`입니다. Boolean은 노드 두 개를
선택해야 합니다. 모든 연산이 일반 그래프 노드로 생성되어 연결·입력 수정,
실행 취소와 재계산을 지원합니다.

`MeshBooleanSplit`에서는 두 닫힌 메시를 선택하고 명령 창에서 분할할 대상을 고릅니다.
다른 메시는 절단 기준으로 남습니다. 대상의 바깥쪽·안쪽 결과를 각각 선택할 수 있으며,
`MeshBooleanSplit 0.000001`처럼 모델 단위 공차를 지정할 수 있습니다.
[Rhino MeshBooleanSplit 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/meshbooleansplit.htm)

메시 연산은 입력 메시당 삼각형 4,096개 이내의 닫힌 형상을 대상으로 합니다.
좌표는 ±1e9, 허용오차는 1e-9~1 범위이며 기본값은 1e-7입니다. 자기 교차,
열린 표면, 뒤집힌 방향, 모서리나 점만 접촉해 비다양체가 되는 결과는 거절합니다.
메시의 곡면 정밀도는 입력 테셀레이션에 따라 결정됩니다.

## 호환팩 설치 위치

Windows CAD 호환팩 설치 스크립트는 현재 사용자의
`%LOCALAPPDATA%\MantisCAD\compat`에 설치합니다. 무설치 앱은 실행 파일 옆에
`compat` 폴더를 둘 수도 있습니다. Linux에서는 호환팩의 설치 스크립트를
사용해 `~/.local/share/mantis-cad/compat`에 설치합니다.

GH 변환기는 `compat/grasshopper/mantis-gh-io` (Windows는 `.exe`) 위치에서
찾습니다. 각 호환팩에 포함된 설치 안내를 따르세요.

개발·사용자 지정 설치에는 `MANTIS_COMPAT_DIR`, `MANTIS_COMPAT_PYTHON`,
`MANTIS_GH_CONVERTER` 환경변수로 위치를 지정할 수 있습니다.

3DM·STEP 입력 파일은 32 MiB, GHX·GH와 요청·결과는 최대 64 MiB의
제한을 적용합니다. 보존하는 원본과 미리보기의 합계 때문에 실제 가져올 수 있는
파일 크기는 더 작아질 수 있습니다. 큰 가져오기 데이터는 프로젝트·서명 기록의
일부이며 서버의 기본 프로젝트 제한(24 MiB)을 넘으면 원격 동기화가 거절됩니다. CAD 작업은 별도 프로세스에서
실행하고 취소 및 2분 제한을 지원합니다. 큰 정의나 복잡한 필렛은 작은 단위로
나누어 처리하세요.
