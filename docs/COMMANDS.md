# Rhino·Grasshopper 방식으로 모델링하기

MantisCAD는 독립 실행형 Rust CAD입니다. Rhino의 명령 중심 모델링과 Grasshopper의
노드 연결 방식을 참고하며, 명령 실행 결과도 수정 가능한 노드·슬라이더·연결로 남깁니다.
Rhino 설치나 라이선스가 필요하지 않습니다.

## 빠른 시작

1. 앱에서 **Commands…** 또는 **Ctrl+K**(macOS: **⌘K**)로 명령창을 엽니다.
2. `Circle 5`를 실행합니다. 생성한 원 노드가 선택됩니다.
3. 다시 명령창에서 `ExtrudeCrv 10`을 실행하면 반지름 5, 높이 10의 메시가 생깁니다.
4. 노드의 숫자 슬라이더나 입력값을 바꾸면 연결된 형상이 갱신됩니다.
5. **Ctrl+Z / Ctrl+Shift+Z**로 명령 하나 전체를 실행 취소·재실행합니다.
   Commit 이후의 서명된 기록은 실행 취소로 변경하지 않습니다.

명령 이름은 대소문자를 구분하지 않고 `_Circle` 같은 접두사를 허용합니다.
숫자는 공백 또는 쉼표로 구분합니다. 명령창의 각도는 **도(degree)**,
노드의 각도 포트는 **라디안**입니다. 길이는 프로젝트에서 일관되게 정한 모델 단위를
사용하며 자동 단위 변환은 없습니다. 명령창에는 검색과 실행 예제가 있습니다.

## 모델링 명령

| 작업 | 입력 예시 | 입력 형상·기준 |
|---|---|---|
| 점 | `Point 1 2 3` | XYZ 좌표 |
| 주석 점 | `Dot 1 2 3 이 모서리 확인` | 모델의 XYZ 위치에 화면을 향하는 고정 크기 라벨 배치 |
| 지시선 주석 | `Leader 0 0 0 2 2 0 \| 확인 필요` | 첫 점에 화살표를 놓고 마지막 점에 설명 연결 |
| 정렬 치수 | `DimAligned 0 0 0 3 4 0 0 4 0` | 두 점 사이의 3D 거리와 치수선 위치 지정 |
| 좌표 치수 | `DimOrdinate`, `DimOrdinate Signed X -4 3 0 -3 7 0` | 작업 평면 원점에서 측정점까지의 X 또는 Y 거리를 표시하고 Signed로 좌표 부호를 표시 |
| 수평·수직 치수 | `Dim Horizontal 0 0 0 3 4 0 0 6 0` | 현재 CPlane의 X축 또는 Y축 방향 거리 측정 |
| 각도 치수 | `DimAngle Points 0 0 0 3 0 0 0 3 0 4 4 0` | 꼭짓점과 두 방향 사이의 각도 표기, 원호를 선택해 원호 각도 표기 가능 |
| 두 직선 사이의 각도 | `DimAngle -1 4 0` | 선택한 두 직선과 치수 위치로 각도를 지정 |
| 반지름·지름 치수 | `DimRadius 5 3 0`, `DimDiameter 5 3 0` | 선택한 원 또는 원호와 라벨 위치 지정 |
| 선 | `Line 0 0 0 10 0 0` | 시작점과 끝점 |
| 폴리라인 | `Polyline 0 0 0 10 0 0 10 10 0` | 2~100개의 XYZ 점, 열린 곡선 |
| NURBS 곡선 | `Curve 0 0 0 5 5 0 10 0 0` | NURBS 제어점을 배치 |
| 점을 지나는 보간 곡선 | `InterpCrv 0 0 0 2 4 0 5 1 1 8 3 0` | 입력한 XYZ 점을 순서대로 통과하는 NURBS |
| 곡선 교차·절단 | `Intersect`, `Split`, `Trim 0.25` | 실제 3D 교차점과 겹침 구간 생성, 커터로 나누거나 지정 부분 제거 |
| 곡선 오프셋 | `Offset -1 round` | 평면 곡선의 외곽을 벌리거나 안쪽으로 줄이기, 코너 연결 방식 선택 |
| 곡선 영역 연산 | `CurveBoolean Union`, `CurveBoolean Pick 2 3 0` | 닫힌 평면 곡선의 합집합·교집합·차집합 또는 지정한 영역의 경계 생성 |
| 코너 라운드·모따기 | `Fillet 1`, `Chamfer 1 2` | 직선·원호를 접선 원호로 연결하거나 두 직선을 모따기 |
| 폴리라인 전체 코너 라운드 | `FilletCorners 0.5` | 폴리라인 또는 직선 복합 곡선의 코너에 같은 반지름 적용 |
| 곡선 연장 | `Extend 2 both` | 열린 곡선의 시작점·끝점 또는 양쪽을 모델 단위 길이만큼 연장 |
| 곡선 구간 추출·분할 | `SubCrv 0.2 0.8`, `SplitCurve 0.5` | 선택 곡선의 0~1 매개변수로 구간을 남기거나 두 토막으로 분할 |
| 곡선 연결·분해 | `Join 0.001`, `Explode` | 선택 곡선의 끝점 연결 또는 폴리라인·복합 곡선의 세그먼트 분리 |
| 폴리라인 꼭짓점 줄이기 | `ReducePolyline 0.1`, `ReducePolyline 0.1 Copy` | 허용 거리 안의 꼭짓점을 제거하고 끝점 또는 닫힘 상태 보존 |
| 블록 정의·삽입 | `Block 0 0 0 Bracket`, `Insert 20 0 0 Bracket Rotation=90 Scale=2` | 여러 객체를 이름 있는 블록으로 묶고 원본 정의에 연결된 인스턴스를 배치 |
| 블록 관리 | `BlockManager` | 이름과 인스턴스 수를 확인하고 보이는 인스턴스를 선택하거나 정의의 이름 변경 |
| 블록 분해 | `ExplodeBlock`, `ExplodeBlock AllBlocks GroupOutput=Yes` | 배치된 블록을 현재 위치의 개별 형상으로 분리하고 선택적으로 그룹으로 묶기 |
| 블록 교체 | `ReplaceBlock Alternate Frame`, `ReplaceBlock Alternate Frame All=Yes` | 배치 위치, 회전, 배율을 유지하며 인스턴스가 참조하는 정의를 교체 |
| 독립 블록 정의 | `CreateUniqueBlock Alternate Frame` | 같은 정의를 쓰는 선택 인스턴스에 독립적인 정의와 편집 기록을 복제 |
| 메시 결합·분리 | `Join`, `JoinCopy`, `SplitDisjointMesh` | 메시를 합치고 연결되지 않은 각 조각을 다시 분리 |
| 메시 부울 분할 | `MeshBooleanSplit` | 절단 메시 내부와 외부에 걸친 대상 부피를 두 조각으로 분리 |
| 메시 검사 | `Check` | 열린 모서리와 잘못되거나 중복된 면을 읽기 전용으로 검사 |
| 퇴화한 메시 면 제거 | `CullDegenerateMeshFaces` | 선택한 메시에서 넓이가 0인 면과 결과에 쓰이지 않는 꼭짓점을 제거 |
| 중복 메시 면 추출 | `ExtractDuplicateMeshFaces`, `ExtractDuplicateMeshFaces 0.00001` | 메시 하나에서 겹친 삼각형의 첫 면을 남기고 나머지를 별도 메시로 추출 |
| 비다양체 주변 면 추출 | `ExtractNonManifoldMeshEdges`, `ExtractNonManifoldMeshEdges MinimumFaceCount=4` | 지정한 수 이상의 면이 공유하는 모서리에 붙은 면을 별도 메시로 분리 |
| 메시 꼭짓점 결합 | `Weld 90`, `Weld 180 0.000001` | 공유 모서리의 면 방향 차이가 지정 각도 이하면 끝점을 합치고 법선을 다시 계산 |
| 메시 모서리 분리 | `Unweld 45`, `Unweld 45 ModifyNormals=No` | 면 방향 차이가 지정 각도 이상인 모서리에서 꼭짓점을 나누고 기존 위치를 보존 |
| 모서리 강조 | `ShowEdges Naked`, `ShowEdgesOff` | 선택 메시의 열린 모서리를 뷰포트에 강조하거나 해제 |
| 모서리 확대 | `ZoomNaked All`, `ZoomNonManifold Next` | 전체 또는 한 모서리에 맞춰 확대하고 앞뒤 모서리로 이동 |
| 메시 면 수 줄이기 | `ReduceMesh 200`, `ReduceMesh 50%` | 삼각형 수를 줄이고 열린 경계와 원본 작업 기록 보존 |
| 메시 부드럽게 하기 | `Smooth 0.3 3`, `Smooth 0.3 3 Axes=Z` | 이웃 꼭짓점의 평균 쪽으로 형상을 조정하고 열린 모서리는 기본적으로 고정 |
| 메시 법선 | `RebuildMeshNormals`, `UnifyMeshNormals` | 꼭짓점 법선을 다시 계산하거나 연결된 면의 방향을 정리 |
| 방향 반전 | `Flip` | 곡선 방향 또는 메시 면과 꼭짓점 법선을 반전 |
| 곡선 재구성 | `Rebuild 12 3` | 제어점 12개와 차수 3의 NURBS 곡선으로 근사 |
| 곡선 매듭 제거 | `RemoveKnot 0.5`, `RemoveKnot 0.5 0.01 Copy` | 정규화된 위치에서 매듭 하나를 제거하고, 지정한 모델 단위 공차로 형상 변화를 제한 |
| 곡선 재근사 | `FitCrv 0.01 3` | 표본 편차가 0.01 이내인 차수 3의 NURBS 곡선 생성, `copy`로 원본 표시 |
| 원·호 | `Circle 5`, `Arc 5 0 180` | 원점의 XY 평면, 반지름·각도 |
| 세 점으로 원·호 만들기 | `Circle3Pt`, `Arc3Pt` | 임의 평면의 세 점을 지나는 원 또는 호 생성 |
| 타원·정다각형 | `Ellipse 5 3`, `Polygon 6 5 circumscribed` | 두 반축의 유리 곡선 또는 닫힌 정다각형 생성 |
| 사각형 | `Rectangle 10 20` | 원점에서 양의 X/Y 방향, 너비·높이 |
| 기본 입체 | `Box 10 20 30`, `Sphere 5` | 크기 또는 반지름 |
| 원통·원뿔·토러스 | `Cylinder 5 10`, `Cone 5 10`, `Torus 5 1` | 반지름·높이 또는 주반지름·관반지름 |
| 돌출 | `ExtrudeCrv 10`, `ExtrudeCrv 0 0 10` | 선택한 곡선, Z 높이 또는 방향 벡터 |
| 회전면 | `Revolve 360` | 선택한 곡선, 원점을 지나는 Z축 |
| 로프트 | `Loft` | 선택한 단면 곡선들을 연결 |
| 제어점 격자로 곡면 만들기 | `SrfControlPtGrid 3 2 2 1` | U·V 점 개수와 차수를 지정해 곡면 메시 생성 |
| 격자의 모든 점을 통과하는 곡면 만들기 | `SrfPtGrid 4 3 3 2` | 각 입력점을 지나는 곡면 메시 생성 |
| 경계 곡선으로 면 만들기 | `EdgeSrf 32` | 열린 경계 2~4개를 따라가는 메시 생성 |
| 단일 레일 스윕 | `Sweep1 32` | 레일을 따라 하나 이상의 단면을 이동하고 단면 사이를 연결 |
| 이중 레일 스윕 | `Sweep2 32` | 두 레일을 경계로 삼아 하나 이상의 단면을 연결 |
| 평면 개구부 막기 | `Cap` | 메시의 분리된 평면 경계에 삼각형 면을 추가해 닫힌 메시 생성 |
| 메시 구멍 메우기 | `FillMeshHoles`, `FillMeshHoles 0.000001` | 하나의 평면에 놓이지 않는 경계도 삼각형으로 메워 닫힌 메시 생성 |
| 메시 구멍 하나 메우기 | `FillMeshHole`, `FillMeshHole 3 0 5` | 열린 경계가 여러 개면 지정한 XYZ 좌표에 가장 가까운 구멍 하나를 메움 |
| 메시 오프셋 | `OffsetMesh 0.5`, `OffsetMesh 0.5 1` | 꼭짓점 법선 방향으로 메시를 이동하거나 경계에 옆면을 붙여 솔리드 생성 |
| 메시 경계 복제 | `DupBorder` | 열린 메시의 테두리를 편집 가능한 폴리라인으로 복제 |
| 와이어프레임 추출 | `ExtractWireframe`, `ExtractWireframe all` | 메시 테두리와 꺾인 모서리, 또는 모든 삼각형 에지를 직선으로 복제 |
| 메시 단면 | `Section 1 z` | Z 좌표 1에서 메시와 평면의 교차 폴리라인 생성 |
| 2D 도면 | `Make2D 10 0 View`, `Make2D Hidden 10 0 World` | 뷰포트 또는 작업 평면 기준으로 가시선이나 숨은선을 월드 XY에 배치 |
| 등간격 단면 | `Contour 1 z` | Z축을 따라 간격 1로 교차 폴리라인 생성 |
| 파이프 | `Pipe 0.5` | 선택한 경로 곡선, 관반지름 |
| 평면 | `PlanarSrf`, `PlanarSrf 128` | 닫힌 경계로 면을 만들고 내부 루프는 구멍으로 처리 |
| 이동·복사 | `Move 10 0 0`, `Copy 10 0 0` | 선택 형상, XYZ 이동량 |
| 뷰포트 이동 핸들 | `Gumball on`, `Gumball off` | 선택한 객체를 작업 평면의 X·Y·Z 축 방향으로 끌어 이동 |
| 회전·배율 | `Rotate 45`, `Scale 2` | 원점·Z축 기준 회전, 균일 배율과 선택적 중심 지정 |
| 3차원 회전 | `Rotate3D 1 2 3 1 3 3 90` | 두 점을 잇는 임의 축을 중심으로 90도 회전 |
| 방향별 배율 | `Scale1D 2 x`, `Scale2D 2 xy`, `ScaleNU 2 3 1` | 한 축, 한 평면, 또는 세 축에 서로 다른 배율 적용 |
| 좌표 맞추기 | `SetPt z 5`, `SetPt xy 2 4 CPlane Copy` | 선택한 축의 좌표를 지정값으로 통일 |
| 곡선 닫기 | `CloseCrv`, `CloseCrv 0.001` | 끝점 조정 또는 직선 연결로 열린 윤곽을 닫음 |
| 객체 정렬 | `Align Left`, `Align Concentric 0 0 0 World` | 객체를 이동해 경계 상자의 가장자리나 중심을 맞춤 |
| 등간격 배치 | `Distribute XAxis Gap`, `Distribute YAxis Center 4 World` | 경계 상자 사이 간격이나 중심 간 거리를 균등하게 배치 |
| 그룹 | `Group Assembly`, `SelGroup Assembly`, `Ungroup` | 객체를 묶고 한 번에 선택하며 그룹을 해제 |
| 거리·각도·곡률 반지름 | `Distance`, `Angle`, `Radius 0.5` | 두 점 사이 거리, 두 방향 사이 각도, 곡선 위치의 곡률 반지름 측정 |
| 기준점 정렬 | `Orient`, `Orient3Pt` | 기준점과 목표점으로 선택 형상의 위치와 방향 맞추기 |
| 곡선·메시 비틀기 | `Twist 0 0 0 0 0 10 90` | 두 점을 지나는 축을 따라 곡선이나 메시를 변형 |
| 곡선·메시 단면 좁히기·넓히기 | `Taper 0 0 0 0 0 10 2 1` | 두 점을 지나는 축을 따라 곡선과 메시 단면의 크기를 조절 |
| 메시·곡선 굽히기 | `Bend 0 0 0 0 0 10 1 0 0 45` | 척추선의 길이를 유지하면서 선택한 메시나 곡선을 원호를 따라 굽힘 |
| 변형 전 케이지 형상 추출 | `ExtractOriginalCaptives` | 원래 위치에서 변형 전 형상을 독립 객체로 복사 |
| 케이지 연결 해제 | `ReleaseFromCage` | 현재 형상과 후속 그래프 연결을 유지한 채 케이지에서 분리 |
| 상자 케이지로 곡선·메시 변형 | `CageEdit 8 0 0 1` | 객체의 경계 상자를 기준으로 편집 가능한 여덟 제어점 생성 |
| 곡선·메시의 일부 늘이기 | `Stretch 0 0 1 0 0 3 2` | 두 축 점 사이만 늘이고 바깥 구간의 형태를 유지 |
| 기울이기 | `Shear 0 0 0 1 0 0 30` | 기준 방향을 따라 거리에 비례해 형상을 기울임 |
| 표면에 객체 방향 맞추기 | `OrientOnSrf 0 0 0 3 1 1` | 지정점에 가장 가까운 메시 면에 객체를 놓고 법선에 정렬 |
| 곡선 위치에 객체 방향 맞추기 | `OrientOnCrv 0 0 0 0.5` | 안내 곡선의 지정 위치에 객체를 놓고 접선 방향으로 회전 |
| 경로를 따라 곡선·메시 배치 | `Flow Stretch` | 기준 직선 위치를 목표 곡선의 호 길이에 대응시켜 형상을 변형 |
| 대칭 | `Mirror yz`, `Mirror 3Point 2 0 0 2 1 0 2 0 1` | 세계 평면 또는 세 점으로 정한 평면을 기준으로 대칭 |
| 작업 평면 설정 | `CPlane 3Point 0 0 1 1 0 1 0 1 2` | 현재 뷰의 그리드를 세 점으로 설정 |
| 직교 그리기 | `Ortho on`, `Ortho off` | 선과 폴리라인을 작업 평면의 축 방향으로 그리기 |
| 그리드·각도 설정 | `Grid 0.5`, `OrthoAngle 30` | 그리드와 스냅 간격, 직교 모드의 각도 간격 설정 |
| 객체 숨기기·격리 | `Hide`, `Show`, `Isolate`, `Unisolate` | 작업 중 뷰포트에 표시할 형상 제어 |
| 객체 선택 | `SelAll`, `SelCrv`, `SelPt` | 전체 또는 형상 종류별로 표시된 객체 선택 |
| 이전 선택 복원 | `SelPrev`, `SelPrev DeselectOthersBeforeSelect=No` | 직전 선택에서 여전히 표시되고 잠금이 풀린 객체를 다시 선택. `No`를 지정하면 현재 선택에 추가 |
| 최근 편집 객체 선택 | `SelLast`, `SelLast DeselectOthersBeforeSelect=No` | 이 작업 공간을 연 뒤 마지막으로 만들거나 편집한 표시 객체를 선택. `No`를 지정하면 현재 선택에 추가 |
| 작업 기록으로 선택 | `SelParents`, `SelChildren`, `SelObjectsWithHistory` | 선택 객체의 원본이나 연결된 결과, 또는 다른 형상을 입력으로 쓰는 표시 객체를 선택 |
| 중복 객체 선택 | `SelDup`, `SelDupAll` | 같은 위치에서 형상이 일치하는 객체 선택. `SelDup`은 그룹마다 처음 만든 객체를 남기고 `SelDupAll`은 함께 선택 |
| 크기별 선택 | `SelSmall 2`, `SelShortCrv 2` | 모델 단위로 지정한 값보다 경계 상자 대각선이 짧은 객체 또는 실제 길이가 짧은 곡선을 선택 |
| 곡선 형태별 선택 | `SelPlanarCrv`, `SelLine`, `SelPolyline` | 한 평면에 놓인 곡선, 선과 곧은 단일 구간 곡선, 폴리라인을 선택 |
| 경계 곡선으로 선택 | `SelBoundary Window`, `SelBoundary Crossing` | 닫힌 곡선을 하나 선택한 뒤 `Window`는 경계 안에 완전히 들어오는 객체, `Crossing`은 경계에 닿거나 안에 들어오는 객체를 선택. `InvertWindow`는 완전히 바깥에 있는 객체, `InvertCrossing`은 일부라도 바깥에 있는 객체를 선택 |
| 연결 곡선 선택 | `SelChain`, `SelChain ChainContinuity=Tangency` | 열린 곡선 하나에서 시작해 끝점끼리 맞닿는 곡선을 따라 선택 |
| 레이어별 선택 | `SelLayer Fixtures`, `SelLayer Pick`, `SelLayerNumber 0` | 레이어 이름, 뷰포트에서 클릭한 객체 또는 `Layer list` 순서로 레이어를 지정해 표시된 객체 선택. 기본 레이어는 번호 0 |
| 메시 상태별 선택 | `SelOpenMesh`, `SelClosedMesh`, `SelNonManifold` | 보이는 메시 중 열린 경계가 있는 메시, 모서리가 닫힌 메시, 세 면 이상이 만나는 모서리가 있는 메시를 선택 |
| 문제가 있는 형상 선택 | `SelBadObjects` | 잘못된 점·곡선 데이터, 길이가 0인 곡선, 면·모서리·법선에 결함이 있는 메시를 선택 |
| 이름 있는 선택 | `NamedSelections save Fixture curves` | 표시된 선택 객체를 저장하고 다시 선택 |
| 이름 있는 뷰 | `NamedView save Detail` | 카메라의 시점·확대 상태와 작업 평면을 저장 |
| 이름 있는 작업 평면 | `NamedCPlane save Fixture side` | 작업 평면을 저장하고 원하는 뷰에서 복원 |
| 레이어 | `Layer add Fixtures`, `ChangeLayer Fixtures` | 형상을 레이어에 배치하고 레이어 단위로 표시하거나 선택 |
| 뷰 확대·맞추기 | `Zoom Selected`, `Zoom Extents`, `Zoom Factor 2` | 선택 형상이나 전체 표시 형상에 맞추거나 지정 배율로 확대 |
| 작업 평면 투영 | `ProjectToCPlane`, `ProjectToCPlane xy` | 점·곡선·메시를 현재 작업 평면 또는 지정한 세계 평면에 직교 투영 |
| 메시 투영 | `Project 0 0 -1` | 점과 곡선을 지정한 방향으로 대상 메시 면에 투영 |
| 메시 최근접 투영 | `Pull 64` | 점과 곡선 표본을 대상 메시의 가장 가까운 위치로 이동 |
| 직선 배열 | `ArrayLinear 5 10 0 0` | 원본 포함 개수, 간격 벡터 |
| 원형 배열 | `ArrayPolar 6 360` | 원본 포함 개수, 원점·Z축 기준 전체 각도 |
| 경로 배열 | `ArrayCrv 8 freeform` | 경로의 길이를 기준으로 등간격 복사 |
| 분할·평가 | `Divide 10`, `EvaluateCurve 0.5` | 선택 곡선의 분할 개수 또는 0~1 매개변수 |
| 곡률 빗살 | `CurvatureComb 32 1` | 곡선, 샘플 수·표시 배율 |
| 연결 검사 | `CurveContinuity 0.001 0.5 0.001` | 곡선 두 개, 간격·각도(도)·곡률 공차 |
| 접선 블렌드 | `BlendCurve 1` | 곡선 두 개, 접선 핸들 배율 |
| 곡선 끝 맞추기 | `Match tangent end start` | 열린 두 곡선의 끝점을 위치·접선·곡률 기준으로 연결 |
| 끝점·방향 | `EndPoints`, `Reverse` | 선택한 곡선 |
| 제어점 추출 | `ExtractPt` | 선택한 곡선의 제어점이나 메시 꼭짓점을 점으로 생성. 객체 내부의 같은 좌표는 한 번만 출력 |
| 뷰포트 절단면 | `ClippingPlane`, `DisableClippingPlane`, `EnableClippingPlane` | 작업 평면 위의 두 모서리로 절단면을 놓고 뷰포트에서 단면을 확인 |
| 곡선 제어점 이동 | `SetControlPoint 2 4 1 0` | 선택한 곡선의 두 번째 제어점을 XYZ 좌표 (4, 1, 0)으로 이동. `Copy`를 붙이면 원본도 표시 |
| 뷰포트 곡선 제어점 | `PointsOn`, `PointsOff` | 선택한 곡선의 제어점을 표시하거나 숨김. 제어점을 끌면 현재 뷰에서 깊이를 유지하며 이동하고, 한 번에 실행 취소 가능 |
| 제어 폴리곤 추출 | `ExtractControlPolygon` | 선택한 곡선의 제어점을 순서대로 이은 폴리라인을 생성. 곡선이 닫혀 있으면 결과도 닫힘 |
| 측정 | `Length`, `Area`, `AreaCentroid`, `Volume`, `BoundingBox` | 닫힌 평면 곡선이나 메시의 면적·면적 중심, 곡선 길이와 메시 체적 |
| 체적 중심 | `VolumeCentroid`, `VolumeCentroid Cumulative` | 닫힌 메시별 체적 중심 또는 체적으로 가중한 전체 중심에 점을 만들고 좌표를 표시 |
| 감싸는 형상 만들기 | `BoundingBox Box`, `BoundingBox CPlane Cumulative=No` | 월드나 작업 평면을 기준으로 선택 형상을 감싸는 메시 상자, 사각형, 선 또는 점 생성 |
| 수열·범위·난수 | `Series 0 1 10`, `Range 0 1 10`, `Random 0 10 10 1` | 시작·간격/끝·개수/분할수, 난수는 마지막 인자가 seed |

명령창에서 `ClippingPlane`을 실행한 뒤 작업 평면 위의 두 모서리를 클릭합니다.
`ClippingPlane -5 -5 5 5 Offset 2`처럼 좌표를 입력할 수도 있습니다. `Offset`은
작업 평면의 법선 방향 거리이고, `Flip`은 보이는 방향을 뒤집습니다. 선택한 절단면을
`DisableClippingPlane`과 `EnableClippingPlane`으로 끄고 켤 수 있습니다.
STL과 DXF 내보내기는 전체 모델 형상을 사용합니다.
[Rhino ClippingPlane 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/clippingplane.htm)

`BoundingBox Box`는 선택 전체를 감싸는 형상을 월드 좌표계에 만듭니다. `CPlane`은
현재 작업 평면을 사용하고, `Cumulative=No`는 객체마다 감싸는 형상을 만듭니다.
`BoundingBox Output=Curves`는 3차원 경계 상자의 여섯 면을 닫힌 사각형 곡선으로 만듭니다.
평면 형상의 경계는 닫힌 사각형 하나로 생성됩니다.
`BoundingBox Output=None`은 선택한 좌표계의 세 치수와 최소·최대 모서리 좌표를
명령 기록에 표시합니다.
[Rhino BoundingBox 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/boundingbox.htm)

`VolumeCentroid`는 닫힌 메시별 체적 중심에 점을 만들고 좌표를 표시합니다.
`VolumeCentroid Cumulative`는 선택한 메시의 체적을 각각 더해 가중 중심을 구합니다.
원본 메시를 편집하면 연결된 중심점도 갱신됩니다. 정확한 B-rep의 체적 중심은
CAD 작업의 **Measure B-reps**에서 확인합니다.
[Rhino VolumeCentroid 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/volumecentroid.htm)

형상 작업은 **3D 형상 또는 노드 에디터의 출력 노드를 선택한 후** 실행합니다.
3D에서는 클릭으로 선택하고 **Shift+클릭**으로 선택을 추가·해제합니다.
드래그는 카메라 회전이며 **Shift/가운데 버튼+드래그**는 화면 이동입니다.
Move·Rotate·Scale·Mirror·Reverse·배열은 원본 노드를 보존하고 그 미리보기를 숨깁니다.
Copy는 원본 미리보기도 유지합니다. 실패한 명령은 일부 노드만 남기지 않습니다.

3D 뷰에서는 형상을 선택하고 도구 메뉴에서 **Move** 또는 **Copy**를 고릅니다.
기준점을 클릭하고 목적점을 클릭하면 현재 작업 평면, 스냅, 직교 설정을 사용해 배치합니다.
기준점을 고르기 전에 Enter를 누르면 선택 형상의 경계 상자 중심이 기준점이 됩니다.
**Copy**는 같은 원본과 기준점으로 여러 목적점을 지정할 수 있고 Enter로 끝냅니다.
[Rhino Move 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/move.htm),
[Rhino Copy 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/copy.htm)

뷰포트의 **Rotate** 도구는 활성 작업 평면에 수직인 축을 기준으로 선택 형상을 회전합니다.
회전 중심을 클릭하거나 Enter로 선택 영역의 중심을 사용한 뒤, 시작 방향과 끝 방향을
클릭합니다. 현재 각도가 화면에 표시됩니다. **Copy**를 켜면 원본도 표시됩니다.
명령 창의 `Rotate 45`는 월드 Z축과 원점을 기준으로 회전합니다.
[Rhino Rotate 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/rotate.htm)

뷰포트의 **Scale** 도구는 중심에서 두 기준점까지의 거리 비율로 선택 형상의 크기를
세 축에서 균일하게 바꿉니다. 중심을 클릭하거나 Enter로 선택 영역의 중심을 사용합니다.
원래 크기와 새 크기를 차례로 지정하면 현재 배율이 화면에 표시됩니다. **Copy**를 켜거나
`Scale 2 1 0 0 copy`처럼 명령하면 원본 미리보기도 유지됩니다.
[Rhino Scale 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/scale.htm)

뷰포트의 **Mirror** 도구에서는 거울선의 두 끝점을 클릭합니다. 거울선과 작업 평면의
법선이 만드는 평면을 기준으로 선택한 형상을 반사합니다. **Copy**를 켜면 원본도 표시됩니다.
명령 창의 `Mirror XAxis`, `Mirror YAxis`, `Mirror ZAxis`는 각각 활성 작업 평면의
XZ, YZ, XY에 해당하는 평면을 사용합니다.
[Rhino Mirror 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/mirror.htm)

`InterpCrv`는 입력점 2~100개를 지나는 NURBS 곡선을 만듭니다. 기본 차수는 3이며
`degree 5`로 바꿀 수 있습니다. 기본 매개변수 간격은 점 사이 거리를 사용하는 `knots chord`입니다.
`knots uniform`은 일정한 간격을, `knots sqrtchrd`는 거리의 제곱근을 사용합니다.
그래프의 **knot spacing** 입력에는 각각 0(균등), 1(거리), 2(거리 제곱근)를 연결합니다.
옵션은 좌표 앞에 입력합니다. `InterpCrv close knots uniform 0 0 0 4 0 0 3 3 0 0 2 0`은
주기적으로 닫힌 곡선을 만듭니다. 닫힌 곡선에는 점이 3개 이상 필요하며 차수는 홀수로 지정합니다.
3D 뷰에서 **InterpCrv** 도구를 골라 점을 클릭할 수도 있습니다. Enter로 열린 곡선을 완성하고,
첫 점을 다시 클릭하면 곡선을 닫습니다.
[Rhino InterpCrv 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/curve.htm#InterpCrv)

`Match`에서는 열린 곡선 두 개를 선택하고 명령창에서 수정할 곡선을 고릅니다.
`position`, `tangent`, `curvature`로 위치(G0), 접선(G1), 곡률(G2)을 지정합니다.
`Match curvature end start`는 수정 곡선의 끝과 기준 곡선의 시작을 연결합니다.
`closest`는 가까운 끝을 고릅니다. 곡선 끝 가까이에 연결부를 만들고 나머지 구간은 보존합니다.
[Rhino Match 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/match.htm)

`ArrayCrv`에서 복사할 형상과 경로를 선택한 뒤 명령창에서 경로를 지정합니다.
`ArrayCrv 8`은 열린 경로 양 끝에 배치하고, 닫힌 경로에서는 시작점을 한 번만 사용합니다.
`ArrayCrv distance 2 reverse`는 경로 끝부터 길이 2마다 배치합니다. `basepoint x y z`는
지정한 기준점을 경로 위에 놓습니다. 기본값 `norotation`은 방향을 유지하고 `freeform`은
경로 접선을 따릅니다. `roadlike`는 작업 평면에 대한 기울기와 좌우 방향을 따르고,
`stairlike`는 작업 평면의 법선 축으로만 회전합니다.
[Rhino ArrayCrv 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/arraycrv.htm)

`Hide`는 선택한 형상을 숨기고 `Show`는 다시 표시합니다. `Isolate`는 선택한 형상만
남기며 `Unisolate`로 복원할 수 있습니다. 선택을 격리한 상태에서도 새 형상이 표시됩니다.
가시성은 현재 작업 공간에 저장되고 뷰포트 선택, 스냅, 표시된 메시의 OBJ 내보내기에
적용됩니다.
[Rhino 객체 가시성 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/hide.htm)

`SelAll`은 화면에 표시된 형상을 모두 선택합니다. `SelCrv`, `SelOpenCrv`,
`SelClosedCrv`, `SelMesh`, `SelPt`, `SelDot`, `SelText`는 형상 종류에 맞는 선택으로 바꿉니다. 출력이 여러
개인 노드는 조건에 맞는 형상이 하나라도 있으면 선택됩니다. `Invert`는 표시된 객체 중
현재 선택에 포함되지 않은 객체를 선택하고, `SelNone`은 선택을 비웁니다.
[Rhino 선택 명령 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/selection_commands.htm)

`Dot X Y Z 내용`은 모델 좌표에 주석을 붙입니다. 뷰를 회전하거나 확대해도 라벨은 화면을
향하고 같은 크기로 표시됩니다. 주석을 클릭한 뒤 `SetDotText 새 내용`으로 바꾸거나 일반
객체처럼 이동·복사할 수 있습니다. `SelDot`은 표시된 주석 점을 선택합니다.
데스크톱에서 Rhino `.3dm` 주석 점의 위치, 텍스트, 글꼴 이름과 높이, 보조 텍스트를
가져오고 다시 내보낼 수 있습니다.
[Rhino 주석 점 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/dot.htm)

`Text 2 | 단면 A`를 입력하고 배치점을 클릭하면 현재 작업 평면의 방향을 따르는
높이 2 모델 단위의 텍스트가 생깁니다. 배치점을 명령으로 지정하려면
`Text 2 X Y Z | 단면 A`를 입력합니다. 텍스트를 선택한 뒤 `SetText 단면 B`로
내용을 수정할 수 있습니다. `SelText`는 화면에 표시된 평면 텍스트를 선택합니다.
[Rhino 텍스트 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/text.htm)

`TextObject 2 | 한글 A`를 입력하고 작업 평면에 배치점을 클릭하면 나눔고딕 글자의 외곽선이
편집 가능한 닫힌 곡선으로 만들어집니다. `TextObject 2 X Y Z | 한글 A`로 배치점을
직접 입력할 수 있습니다. 글자의 내부 윤곽도 별도 곡선으로 보존합니다.
`TextObject Surface 2 | 한글 A`는 글자 안의 구멍을 유지하면서 외곽선을 평면 메시로
채웁니다. 편집 가능한 원본 곡선은 모델 그래프에 연결됩니다.
`TextObject Solid 2 0.5 | 한글 A`는 글자 구멍을 보존한 채 두께 0.5의
닫힌 메시를 작업 평면의 법선 방향으로 만듭니다.
[Rhino TextObject 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/textobject.htm)

`Leader 확인 필요`를 입력한 후 화살표 위치와 지시선 꼭짓점을 순서대로 클릭하고 Enter를
누릅니다. 명령으로 직접 배치할 때는 XYZ 좌표 2~32개 뒤에 `|`와 설명을 입력합니다.
지시선을 선택한 뒤 `SetLeaderText 새 설명`으로 설명을 바꿀 수 있습니다.
[Rhino 지시선 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/leader.htm)

`DimAligned`만 입력하면 뷰포트에서 측정할 두 점과 치수선이 지나갈 위치를 차례로
클릭합니다. 좌표 9개를 명령창에 입력해도 됩니다. 치수는 두 점 사이의 실제 3D 거리를
모델 단위로 표시하며, 치수를 축척하면 표시된 거리가 다시 계산됩니다.
[Rhino 정렬 치수 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/dimension_commands.htm#DimAligned)

`Dim`은 두 점을 현재 CPlane에 투영하고 X축의 수평 거리 또는 Y축의 수직 거리를
표시합니다. `Horizontal` 또는 `Vertical`로 방향을 고정할 수 있습니다. 명령 이름만
입력하면 두 점을 찍은 뒤 세 번째 점의 위치에 따라 방향을 선택합니다.
[Rhino 수평·수직 치수 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/dimension_commands.htm#Dim)

`Dim Continue`는 같은 치수선에 이어지는 구간 치수를 만듭니다. 뷰포트에서 첫 두
측정점과 치수선 위치를 지정한 뒤 다음 측정점을 추가하고 Enter로 끝냅니다.
`Dim Horizontal Continue 0 0 0 3 0 0 0 2 0 8 1 0`처럼 좌표를 입력해도 됩니다.
인접 치수는 끝점을 공유하며 한 번의 실행 취소로 함께 되돌릴 수 있습니다.
`Dim Baseline`은 한 기준점에서 여러 측정점까지의 길이를 서로 평행한 치수선으로
표시합니다. 첫 치수선 위치가 나머지 치수선을 배치할 방향과 간격을 정합니다.
`Dim Baseline Horizontal 0 0 0 3 0 0 0 2 0 8 1 0`은 같은 기준점에서 길이 3과
8의 치수를 만듭니다. 뷰포트에서도 점을 선택하고 Enter로 끝낼 수 있습니다.

`DimRotated`는 현재 CPlane X축에서 지정한 방향으로 선형 치수를 만듭니다.
`DimRotated 30`은 30° 방향을 정한 뒤 두 측정점과 치수선 위치를 클릭합니다.
각도 없이 시작하면 먼저 뷰포트에서 두 점으로 방향을 정합니다. 각도 뒤에 측정점 두 개와
치수선 위치의 XYZ 좌표를 입력해도 됩니다.
[Rhino 회전 치수 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/dimension_commands.htm#DimRotated)

[Rhino 선형 치수 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/dimension_commands.htm#Dim)

`DimOrdinate`의 기본 레이블은 원점에서 측정점까지의 거리를 양수로 표시합니다.
`DimOrdinate Signed X -4 3 0 -3 7 0`처럼 `Signed`를 지정하면 좌표 부호를 표시합니다.
MantisCAD 도면에는 표시 방식과 좌표가 함께 저장됩니다. DXF로 내보낸 치수에는
편집 가능한 좌표와 선택한 표시 방식으로 그린 치수 그림이 들어갑니다.
[Rhino 좌표 치수 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/dimension_commands.htm#DimOrdinate)


`DimArea`는 선택한 메시나 닫힌 평면 곡선의 면적을 원본에 연결된 주석으로
표시합니다. `DimArea`로 뷰포트에서 위치를 선택하거나
`DimArea Text 1 0 3 0`처럼 글자 높이와 XYZ 위치를 입력합니다.
원본 도형의 크기가 바뀌면 주석의 면적 값이 함께 갱신됩니다.

`DimArea Leader`는 면적 주석을 화살표가 달린 지시선으로 배치합니다. 화살표와
지시선의 점을 차례로 클릭한 뒤 Enter로 끝냅니다. `DimArea Leader 1 0 0 3 2 0 6 2 0`처럼
두 개 이상의 XYZ 좌표를 입력할 수도 있습니다.
[Rhino 면적 치수 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/dimension_commands.htm#DimArea)

`DimCurveLength`는 선택한 곡선의 전체 길이를 원본에 연결된 주석으로 표시합니다.
`DimCurveLength Text 1 0 3 0`으로 글자 높이와 XYZ 위치를 입력하거나, 명령을
실행한 뒤 뷰포트에서 위치를 선택합니다. `DimCurveLength Leader`로 지시선을
선택한 경우 점을 차례로 클릭한 뒤 Enter를 누르면 배치됩니다.
[Rhino 곡선 길이 치수 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/dimension_commands.htm#DimCurveLength)

`DimVolume`은 선택한 닫힌 메시의 부피를 원본에 연결된 주석으로 표시합니다.
`DimVolume Text 1 0 3 0`으로 글자 높이와 XYZ 위치를 입력하거나, 뷰포트에서
위치를 선택합니다. `DimVolume Leader`는 화살표가 달린 지시선으로 배치합니다.
메시의 경계가 닫혀 있고 면 방향이 일관되어야 합니다.
[Rhino 부피 치수 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/dimension_commands.htm#DimVolume)

`Hatch Lines 1 45`는 선택한 닫힌 평면 곡선 안에 간격 1, 각도 45도의
평행선을 그립니다. 작업 평면(CPlane)이 패턴의 기준점과 방향을 정합니다.
안쪽 경계는 구멍을 만들며 구멍 안쪽의 경계는 다시 채웁니다. 같은 평면의
경계가 서로 교차하거나 닿지 않아야 합니다. 원본 경계 곡선과 패턴 설정을
수정하면 해치 선이 갱신됩니다. `Hatch Solid`는 같은 경계의 내부를
채운 평면 메시로 표시합니다. 구멍과 섬을 유지하고 원본 경계가 바뀌면
채우기 영역을 다시 계산합니다. `Hatch Cross 2 30`은 간격 2, 각도 30도와
120도의 직교 선을 같은 경계 안에 그립니다.
[Rhino 해치 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/hatch.htm)

`RevCloud Curve Divide 12 Angle 120`은 선택한 평면 곡선을 따라 원호 12개로
수정 구름을 그립니다. 원호 각도는 90도부터 180도까지 지정할 수 있습니다.
닫힌 곡선에서는 원호가 바깥으로 불어나고, `Flip`을 붙이면 방향이 뒤집힙니다.
원의 반지름처럼 원본 곡선의 치수를 변경하면 수정 구름도 갱신됩니다.
`RevCloud Curve Length 2 Angle 120`은 현의 목표 길이 2에 맞춰 원호 수를
계산합니다. 원본 길이나 목표 길이를 바꾸면 원호 수를 다시 계산합니다.
선택한 곡선이 없을 때 `RevCloud`로 뷰포트에 점을 찍어 원호를 그립니다.
Enter로 끝내거나 첫 점을 다시 클릭해 닫습니다. `RevCloud Points Close Angle 120 0 0 0 4 0 0 4 3 0`처럼
XYZ 좌표를 입력해 닫힌 수정 구름을 만들 수도 있습니다.
[Rhino 수정 구름 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/revcloud.htm)

`DimAngle Points`는 꼭짓점, 두 방향을 정하는 점, 치수 원호 위치를 차례로 지정합니다.
치수 원호를 어느 쪽에 놓는지에 따라 내각 또는 180°가 넘는 바깥쪽 각도를 표시합니다.
원호를 선택하고 `DimAngle`을 실행하면 원본에 연결된 치수가 만들어집니다.
같은 평면의 직선 두 개를 선택하면 연장선의 교점을 꼭짓점으로 사용합니다. 두 선
사이에서 치수 원호를 놓을 쪽에 따라 예각 또는 둔각을 표시합니다. 좌표를 입력하거나
뷰포트에서 위치를 선택할 수 있습니다.
[Rhino 각도 치수 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/dimension_commands.htm#DimAngle)

`DimRadius`와 `DimDiameter`는 선택한 원 또는 원호의 평면에 치수를 배치합니다.
라벨 좌표를 입력하거나, 명령 이름만 입력한 뒤 뷰포트에서 라벨 위치를 클릭합니다.
치수는 원본 곡선에 연결되므로 원본의 반지름을 바꾸면 자동으로 갱신됩니다.
[Rhino 반지름·지름 치수 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/dimension_commands.htm#DimRadius)

`SelBadObjects`는 표시된 형상에서 잘못된 정의와 메시 결함을 검사합니다.
예를 들어 같은 위치를 잇는 선, 잘못된 NURBS 매듭, 중복 면, 비다양체 모서리를
선택합니다. 정상적인 열린 메시도 모델에 함께 둘 수 있습니다.

`CullDegenerateMeshFaces`는 남은 면의 방향과 분리된 꼭짓점을 보존합니다.
정상 면이 하나 이상 남으면 정리된 결과를 원본 노드에 연결하고 원본 미리보기를
숨깁니다. 원본은 작업 기록에서 계속 편집할 수 있습니다.
[Rhino CullDegenerateMeshFaces 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/culldegeneratemeshfaces.htm)

`ExtractDuplicateMeshFaces`는 메시의 꼭짓점 위치를 지정한 공차로 비교합니다.
기본 공차는 모델 단위로 0.0000001입니다. 남은 면과 중복 면은 독립적으로
선택할 수 있으며 두 결과 모두 원본 메시와 연결됩니다.
[Rhino ExtractDuplicateMeshFaces 공식 도움말](https://docs.mcneel.com/rhino/8mac/help/en-us/commands/extractmeshfaces_commands.htm#ExtractDuplicateMeshFaces)

`ExtractNonManifoldMeshEdges`의 기본값은 한 모서리를 공유하는 서로 다른 면
3개입니다. `ExtractHangingFacesOnly=Yes`는 열린 모서리도 가진 면만 추출합니다.
남은 면과 추출한 면은 원본의 방향과 꼭짓점을 보존한 별도 메시입니다.
[Rhino ExtractNonManifoldMeshEdges 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/extractmeshedges.htm#ExtractNonManifoldMeshEdges)

`Weld`의 첫 인자는 도 단위 각도입니다. 두 번째 인자는 꼭짓점 거리 공차이며
기본값은 모델 단위로 0.0000001입니다. 한 점에서만 만나는 메시 조각은
별도 꼭짓점을 유지합니다.
[Rhino Weld 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/weld.htm)

`Unweld`는 각 모서리 양쪽의 꼭짓점을 같은 위치에 따로 두어 꺾인 면을 살립니다.
기본값은 분리된 면의 방향에 맞게 법선을 다시 계산합니다.
`ModifyNormals=No`를 지정하면 원래의 부드러운 음영을 유지합니다.
[Rhino Unweld 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/weld.htm#Unweld)

`ReduceMesh 200`은 목표 삼각형 수를 지정합니다. `ReduceMesh 50%`는 선택한
메시마다 현재 삼각형 수를 절반으로 줄이도록 계산합니다.
`PlanarOnly=Yes`를 붙이면 같은 평면의 면만 단순화합니다. 열린 경계 꼭짓점은
고정되고, 면을 뒤집거나 인접 관계를 바꾸지 않고 더 줄일 수 없으면 먼저 멈춥니다.
[Rhino ReduceMesh 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/reducemesh.htm)

`Smooth`는 선택한 메시의 꼭짓점 위치를 이웃 꼭짓점 기준으로 조정합니다.
기본값은 강도 0.3과 한 단계입니다. `Axes=Z`처럼 월드 좌표의 이동 방향을 제한할
수 있습니다. 열린 경계도 이동하려면 `FixBoundaries=No`를 지정합니다.
[Rhino Smooth 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/smooth.htm)

`FillMeshHoles`는 닫힌 경계 고리를 삼각형으로 메우며 원본 노드를
작업 기록에 보존합니다. 공차를 생략하면 모델 단위로 0.0000001을 사용합니다.
[Rhino FillMeshHoles 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/fillmeshhole.htm#FillMeshHoles)

`FillMeshHole`는 열린 경계가 하나면 좌표를 생략할 수 있습니다. 여러 경계가
열려 있다면 경계 가까이의 모델 좌표를 XYZ로 지정합니다. 다른 개구부는 계속
열려 있습니다.
[Rhino FillMeshHole 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/fillmeshhole.htm#FillMeshHole)

`SelLast`는 가져온 객체나 여러 객체를 만든 한 번의 작업을 함께 선택합니다.
변경된 입력에 연결된 형상도 포함하며, 숨겨졌거나 잠긴 객체는 선택에서 제외합니다.
노드 배치, 레이어나 그룹 속성 변경은 최근 형상 편집 기록에 포함하지 않습니다.

`SelParents`와 `SelChildren`은 연결을 따라 가장 가까운 표시 객체를 선택합니다.
계속 같은 명령을 실행해 원본이나 결과의 다음 단계로 이동할 수 있습니다.
`DeselectOthersBeforeSelect=No`는 원래 선택을 유지합니다. 선택을 비우고
`SelParents All` 또는 `SelChildren All`을 실행하면 모델의 모든 원본 또는
결과를 선택합니다.

`SelChain`은 열린 곡선 하나를 선택한 상태에서 시작합니다. `Direction=Forward`는
곡선의 끝점에서, `Direction=Backward`는 시작점에서 이어집니다. 기본값
`Direction=Both`는 양쪽 끝점을 사용합니다. 기본 끝점 간격은 모델 단위로
0.001이며 `GapTolerance=0.01`처럼 설정할 수 있습니다.
`ChainContinuity=Tangency AngleTolerance=5`는 접선 방향 차이를 5도로 제한합니다.
분기에서 멈추며 `SelChain All`을 지정하면 모든 연결 분기를 선택합니다.

`NamedSelections save Fixture curves`는 현재 선택을 이 기기의 작업 공간에 저장합니다.
뷰포트의 **Selections** 메뉴 또는 `NamedSelections select Fixture curves`로 표시된
구성원을 다시 선택합니다. `add`로 현재 선택을 합치고 `replace`로 대체할 수 있습니다.
`list`는 이름 목록을 표시하고 `delete`는 선택 세트를 삭제합니다.
[Rhino NamedSelections 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/namedselections.htm)

`NamedView save Fixture Top`은 현재 카메라와 작업 평면을 작업 공간에 저장합니다.
뷰 드롭다운에서 저장된 뷰를 선택하거나 `NamedView restore Fixture Top`으로 복원합니다.
같은 이름을 갱신하려면 `NamedView update`, 삭제하려면 `NamedView delete`에 이름을
입력합니다.
[Rhino NamedView 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/namedview.htm)

`NamedCPlane save Fixture side`는 작업 평면의 원점과 축을 이 기기의 작업 공간에
저장합니다. `NamedCPlane restore Fixture side` 또는 뷰포트의 **CPlanes** 메뉴로
현재 뷰의 작업 평면에 적용할 수 있습니다. 카메라의 방향과 확대 상태는 유지됩니다.
`list`는 저장된 이름을 표시하며, `update`와 `delete` 뒤에 이름을 입력하면 해당 평면을
갱신하거나 삭제할 수 있습니다.
[Rhino NamedCPlane 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/namedcplane.htm)

`Layer add Fixtures`로 레이어를 만들고 `Layer current Fixtures` 또는 뷰포트의
**Layers** 메뉴에서 현재 레이어로 지정합니다. 새로 그린 형상은 현재 레이어에 추가되며
이동이나 대칭으로 만든 결과는 원본 레이어를 이어받습니다. 기존 형상은 선택한 뒤
`ChangeLayer Fixtures`로 옮길 수 있습니다.

**Layers** 메뉴의 확인란이나 `Layer hide Fixtures`, `Layer show Fixtures`로 표시
상태를 바꿉니다. `Layer select Fixtures`는 해당 레이어에 표시된 형상을 선택합니다.
`Layer rename Fixtures | Assembly`로 이름을 바꾸고 `Layer delete Assembly`로 빈
레이어를 삭제합니다. `Layer color Fixtures #8040FF`는 레이어에 색을 지정하고
`Layer color Fixtures default`는 기본 표시 색으로 돌립니다. 레이어 정의, 표시 상태,
색상은 모델에 저장되며 현재 레이어는 이 기기의 작업 공간에 저장됩니다.
[Rhino Layer 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/layer.htm)

두 개 이상의 객체나 그룹을 선택하고 `Group Assembly`를 실행하면 하나의
그룹으로 묶입니다. 뷰포트에서 구성 요소를 클릭하거나 `SelGroup Assembly`를
입력하면 화면에 표시된 구성 요소가 함께 선택됩니다. `SetGroupName`으로
이름을 바꿀 수 있습니다. `Ungroup`은 바깥쪽 그룹만 해제하고, `UngroupAll`은
안에 있는 그룹까지 해제합니다. 그룹과 이름은 모델에 저장됩니다.
[Rhino Group 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/group.htm)

**Move handles**를 켜거나 `Gumball on`을 실행하면 선택 객체에 축 핸들이
표시됩니다. X, Y 또는 Z 핸들을 끌면 현재 작업 평면의 해당 축을 따라 이동량이
표시됩니다. 가운데 사각형을 끌면 선택 위치를 지나는 작업 평면의 X·Y 방향으로
이동합니다. 놓으면 한 번의 실행 취소로 되돌릴 수 있습니다.
끌다가 Esc를 누르면 취소됩니다.
[Rhino Gumball 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/gumball.htm)

`SetPt z 5`는 선택된 점·곡선·메시의 Z 좌표를 5로 맞추고 X와 Y는 유지합니다.
축을 여러 개 지정하면 축 순서대로 값을 입력합니다. `CPlane`을 붙이면 현재 작업 평면
좌표를 쓰고, 끝에 `Copy`를 붙이면 원본을 남깁니다.
뷰포트에서는 **SetPt** 도구를 열고 맞출 축을 고른 뒤 클릭하거나 스냅으로 기준점을
지정할 수 있습니다. 포인터 옆에 현재 작업 평면의 좌표가 표시됩니다.
[Rhino SetPt 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/setpt.htm)

`CloseCrv`는 열린 윤곽의 시작점과 끝점을 연결합니다. 기본 허용 오차는
0.001 모델 단위이며, 더 큰 틈에는 원래 곡선에 직선 구간을 추가합니다.
허용 오차 안에서는 가능한 경우 끝점을 맞춥니다. 결과는 `PlanarSrf`나 `CurveBoolean`의
닫힌 입력으로 쓸 수 있습니다.
[Rhino CloseCrv 공식 도움말](https://docs.mcneel.com/rhino/8mac/help/en-us/commands/closecrv.htm)

`Align Left`는 현재 작업 평면에서 선택 객체의 경계 상자 왼쪽을 전체 선택 범위의
왼쪽에 맞춥니다. `Right`, `Bottom`, `Top`, `HorizCenter`, `VertCenter`,
`Concentric`도 사용할 수 있습니다. 선택적으로 세계 XYZ 기준점을 입력하고 끝에
`World`를 붙이면 세계 축을 사용합니다. 정렬에서 쓰지 않는 축의 좌표와 각 객체의
치수는 유지됩니다. 호와 NURBS 곡선의 경계는 샘플에서 계산됩니다.
[Rhino Align 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/align.htm)

객체 3개 이상을 선택하고 `Distribute XAxis Gap`을 실행하면 작업 평면 X축에서
양끝 객체를 고정한 채 경계 사이 간격을 맞춥니다. `Center`는 중심 간 간격을
사용합니다. 숫자로 간격을 지정하면 정렬 순서의 첫 객체를 기준으로 배치합니다.
`YAxis`와 `ZAxis`도 선택할 수 있으며, 끝에 `World`를 붙이면 세계 축을 사용합니다.
[Rhino Distribute 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/align.htm#Distribute)

같은 평면의 닫힌 곡선 2개 이상을 선택하고 `CurveBoolean Union` 또는
`CurveBoolean Intersection`을 실행합니다. `CurveBoolean Difference`는 명령 창에서 고른
기준 곡선의 영역에서 나머지를 뺍니다. `CurveBoolean Pick 2 3 0`은 세계 좌표
`(2, 3, 0)`을 포함하는 연결 영역을 남깁니다. 결과는 원본이 유지된 상태에서 생성되는
폴리라인입니다. 곡선의 샘플 수는 기본 128이며 명령 끝에 원하는 수를 지정할 수 있습니다.
구멍이 있는 결과는 안팎 경계를 함께 선택해 `PlanarSrf`로 면을 만들 수 있습니다.
[Rhino CurveBoolean 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/curveboolean.htm)

`Zoom Selected`는 선택된 표시 형상을 뷰에 맞춥니다. `Zoom Extents`는 뷰에 보이는 형상
전체에 맞추며 **F**도 같은 방식으로 동작합니다. `Zoom Factor 2`는 배율을 두 배로 높입니다.
`Zoom Target 8 9 0`은 카메라가 바라보는 중심을 지정하며 뒤에 확대 배율을 추가할 수 있습니다.
[Rhino Zoom 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/zoom.htm)

연결할 선·호·NURBS를 선택하고 `Join`을 실행합니다. 기본 공차는 모델 단위로
0.001이며 `Join 0.01`처럼 바꿀 수 있습니다. 연결된 곡선은 필요할 때 방향을
뒤집고 복합 곡선으로 묶습니다. 공차 안에 남은 간격은 짧은 선으로 메워 원래 곡선
형상을 보존합니다. 어느 끝점에 연결할지 모호한 분기점은 연결하지 않습니다.
닫힌 결과는 `PlanarSrf`와 `ExtrudeCrv`의 프로파일로 사용할 수 있습니다.

`PlanarSrf`에서 바깥 경계와 안쪽 경계를 함께 선택하면 구멍이 있는 면이 생깁니다.
구멍 안에 있는 경계는 별도의 섬으로 남고, 일부만 겹치는 경계는 각각 면을 만듭니다.
같은 면에 속한 구멍끼리 교차하면 경계를 수정해야 합니다. 분리된 면은 각각 선택할 수
있습니다. 곡선의 기본 분할 수는 32이며, `PlanarSrf 128`처럼 바꿀 수 있습니다.
[Rhino PlanarSrf 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/planarsrf.htm)

`Explode`로 폴리라인과 복합 곡선의 세그먼트를 각각 선택할 수 있습니다.
두 명령 모두 원본 노드를 숨기고 이전 입력과 연결은 유지합니다. 여러 결과가 나오면
명령 실행 시점의 각 위치에 **List Item** 노드를 만듭니다. 원본 수정으로 결과 수가
바뀌면 **Join Curves** 또는 **Explode Curves**의 전체 출력에서 필요한 항목을 다시 연결합니다.
명령 하나에서 최대 256개 결과를 만들 수 있습니다.

메시를 선택하고 `Join`을 실행하면 위치와 꼭짓점 법선을 유지하면서 메시 하나로 합칩니다.
`ReducePolyline`은 선분으로 이루어진 곡선을 지정한 모델 단위 공차로
단순화합니다. 열린 곡선은 끝점을, 닫힌 곡선은 시작점과 닫힘 상태를
보존합니다. `Copy`를 붙이면 원래 미리보기도 함께 표시합니다.
[Rhino ReducePolyline 공식 도움말](https://docs.mcneel.com/rhino/8mac/help/en-us/commands/reducepolyline.htm)

`Block 0 0 0 Bracket`은 선택한 객체를 XYZ 기준점에 연결하고 첫 인스턴스를
만듭니다. `Insert 20 0 0 Bracket Rotation=90 Scale=2`는 그 정의를 참조하는
인스턴스를 배치하고 월드 Z축 회전과 균일 배율을 적용합니다.
정의에 연결된 원본을 편집하면 기존 인스턴스에도 반영됩니다.
`BlockManager`에서 블록 정의의 이름을 바꾸면 연결된 인스턴스의 이름도 바뀝니다.
MantisCAD에서 만든 블록을 `.3dm`으로 내보내면 Rhino의 블록 정의와 인스턴스로
저장됩니다. 삽입 위치, 회전, 배율과 인스턴스 레이어가 함께 저장됩니다.
[Rhino Block 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/block.htm)

`ExplodeBlock`은 선택한 블록과 그 안의 중첩 블록을 현재 위치에서 편집 가능한
개별 형상으로 분리합니다. `AllBlocks`를 붙이면 화면에 보이는 잠금 해제 블록을
분해합니다. `GroupOutput=Yes`는 같은 인스턴스에서 나온 결과를 함께 묶습니다.
분해된 형상은 현재 배치를 유지하며 이후 블록 정의를 편집해도 함께 바뀌지 않습니다.
[Rhino ExplodeBlock 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/explode.htm)

`ReplaceBlock Alternate Frame`은 선택한 인스턴스에서 참조하는 정의를 바꿉니다.
`All=Yes`를 붙이면 선택한 인스턴스와 같은 정의를 사용하는 숨겨지거나 잠긴
인스턴스에도 적용합니다. 각 인스턴스의 위치, 회전, 배율과 레이어는 유지됩니다.
[Rhino ReplaceBlock 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/block.htm#ReplaceBlock)

`CreateUniqueBlock`은 같은 정의를 쓰는 선택 인스턴스의 배치를 유지하면서
별도의 정의를 만듭니다. 이름을 생략하면 사용 가능한 복사본 이름을 붙입니다.
새 정의의 구성 형상을 편집하면 새 정의를 사용하는 배치에 반영됩니다.
구성 형상에 들어 있던 중첩 블록은 기존 정의를 계속 참조합니다.
[Rhino CreateUniqueBlock 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/block.htm#CreateUniqueBlock)

`JoinCopy`는 원래 곡선이나 메시의 미리보기도 남깁니다. `SplitDisjointMesh`는 공차 안에서
같은 모서리를 공유하는 면을 묶어 각각 선택 가능한 메시로 분리합니다. 기본 공차는
`0.0000001`이며 숫자를 입력해 바꿀 수 있습니다. 한 번에 최대 32,768개 삼각형을 처리합니다.
[Rhino Join 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/join.htm)
[Rhino SplitDisjointMesh 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/splitdisjointmesh.htm)

선택한 메시에서 `Check`를 실행하면 잘못된 꼭짓점·면, 중복된 면, 열린 모서리,
비다양체 모서리, 면 방향이 일치하지 않는 모서리와 꼭짓점 법선 문제를 보고합니다. `Check 0.001`처럼
모서리 검사 공차를 지정할 수 있습니다. **Mesh Check** 창에서 보고서를 복사합니다.
[Rhino Check 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/check.htm)

`ShowEdges Naked`는 선택한 메시에서 한 면에만 닿는 열린 모서리를 강조합니다.
`ShowEdges NonManifold`는 세 면 이상이 공유하는 모서리, `ShowEdges All`은
메시의 삼각형 모서리를 모두 표시합니다. 모서리 일치 공차는 모드 뒤에 입력합니다.
강조는 표시 중인 형상을 따라 갱신되며 `ShowEdgesOff`로 지울 수 있습니다.
[Rhino ShowEdges 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/showedges.htm)

`ZoomNaked`와 `ZoomNonManifold`는 해당 모서리를 강조하고 카메라를 모서리에 맞춥니다.
기본값은 첫 모서리이며 `Current`는 현재 모서리, `Next`와 `Previous`는 인접한 목록 항목,
`All`은 해당 모서리 전체에 맞춥니다. 하나씩 이동할 때 현재 모서리는 다른 색으로 표시됩니다.
[Rhino ZoomNaked 및 ZoomNonManifold 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/showedges.htm#ZoomNaked)

`RebuildMeshNormals`는 현재 면 방향을 기준으로 꼭짓점 법선을 다시 계산합니다.
`UnifyMeshNormals`는 같은 모서리를 공유하는 면의 방향을 통일하면서 각 연결 조각에서
뒤집는 면의 수를 최소화합니다. 꼭짓점 위치와 분리된 꼭짓점으로 만든 음영 경계가 유지됩니다.
기본 모서리 공차는 `0.0000001`이며 `UnifyMeshNormals 0.001`처럼 조절할 수 있습니다.
[Rhino RebuildMeshNormals 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/rebuildmeshnormals.htm)
[Rhino UnifyMeshNormals 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/unifymeshnormals.htm)

`Flip`은 곡선의 시작과 끝 방향을 바꾸고 메시의 면 순서와 꼭짓점 법선을 반전합니다.
곡선의 모양과 메시 꼭짓점 위치는 유지되며, 곡선과 메시를 함께 선택해 한 번에 실행할 수 있습니다.
[Rhino Flip 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/flip.htm)

`SubCrv`는 시작·끝 매개변수 사이의 형상을 남깁니다. `SplitCurve`는 내부
매개변수에서 나눈 두 구간을 각각 선택할 수 있게 만듭니다. 둘 다 원본 노드를
숨기고 입력 연결을 유지합니다. 원·호의 해석적 형상과 NURBS의 유리 형상은
보존됩니다. 복합 곡선은 구간을 자른 뒤 세그먼트별 매개변수를 다시 배정합니다.

두 개 이상의 곡선을 선택하고 `Intersect`를 실행하면 교차점과 겹치는 구간이 생성됩니다.
같은 선택에서 `Split` 또는 `Trim 0.25`를 입력한 뒤 명령창에서 자를 대상을 고르세요.
`Split`은 나뉜 구간을 모두 남기고, `Trim 0.25`는 대상 곡선의 0.25 매개변수를
포함하는 구간만 제거합니다. 두 명령은 대상의 미리보기를 숨기고 나머지 선택 곡선을
커터로 유지합니다. `Trim 0.25 0.0001`처럼 마지막 인자로 공차를 지정할 수 있으며,
기본 공차는 모델 단위로 0.000001입니다.

교차 계산은 모델의 3D 좌표를 사용합니다. 직선·원호의 교차와 겹침은 해석적으로
계산하고 NURBS는 유리 베지에 구간의 경계를 세분화합니다. 서로 다른 정식으로
표현된 복잡한 NURBS 겹침은 계산 한도에 도달할 수 있습니다. 자른 결과의 형상은
원래 곡선의 구간을 그대로 사용합니다. 표면과 입체의 교차에는 별도의 연산을 사용합니다.

평면 곡선을 선택하고 `Offset 1`을 실행하면 곡선 진행 방향의 왼쪽에 평행 곡선을 생성합니다.
음수 거리는 오른쪽에 해당하며, 원과 호는 자체 평면의 법선을 기준으로 합니다. 그래프에선
법선 입력으로 기준 방향을 직접 지정할 수 있습니다. `Offset -1 round 0.001`처럼
연결 방식과 모델 단위 공차를 지정할 수 있습니다. 기본 코너는 접선 연장으로 날카롭게 연결하는 `sharp`이며 `round`,
`chamfer`, `smooth`, `open`도 사용할 수 있습니다. 원본 곡선도 계속 표시합니다.

직선·원·호는 해석적 형상을 유지하고, 차수 1–25인 NURBS 오프셋은 공차에 따라 표본 간격을 조절한
폴리라인으로 생성합니다. 안쪽 코너는 인접 오프셋 구간의 교차점에서 자릅니다.
서로 떨어진 구간에 생기는 자체 교차는 후속 `Trim`·`Split` 연산에서 다룰 수 있습니다.

NURBS와 폴리라인의 내부 매듭은 `RemoveKnot`으로 제거합니다. 첫 번째 인자는 0과 1
사이의 정규화된 매듭 위치입니다. 공차의 기본값은 모델 단위로 0.000001이며,
`Copy`를 붙이면 원본도 표시합니다.
[Rhino RemoveKnot 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/removeknot.htm)

`RemoveMultiKnot`은 같은 위치에 반복된 내부 매듭을 전체 형상 공차 안에서 줄입니다.
기본 동작은 곡선 차수만큼 반복된 매듭을 보존합니다. `RemoveMultiKnot 0.01 Full`은
완전 중복 매듭도 제거 대상으로 포함합니다.
[Rhino RemoveMultiKnot 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/insertcontrolpoint.htm#RemoveMultiKnot)

`Rebuild 12 3`은 선택한 곡선을 제어점 12개와 차수 3의 균일 NURBS 곡선으로
근사합니다. 닫힌 곡선은 주기 스플라인으로 만들고 열린 곡선은 양 끝점을 유지합니다.
`Rebuild 12 3 1`은 열린 곡선의 양 끝 접선 방향도 유지합니다. 차수는 1–11이며
제어점 수는 차수보다 커야 하고 최대 100개입니다. 그래프의 편차 출력은 같은
매개변수에서 표본을 비교한 최대 거리입니다.

`Area`는 닫힌 평면 곡선이 둘러싼 면적과 메시의 삼각형 표면적을 계산합니다.
`AreaCentroid`는 선택한 형상마다 면적 중심에 점을 만들고, 그래프에서 면적도 출력합니다.
원·정확한 타원·직선 윤곽은 해석적으로 계산하고, 그 밖의 곡선 구간은 표본으로 근사합니다.
곡선 윤곽은 스스로 교차하지 않는 단일 루프여야 합니다.

`Fillet`은 같은 평면에 놓인 두 직선 또는 열린 원호를 접선 원호로 연결합니다.
원호를 포함한 조합에서는 서로 가장 가까운 두 끝을 연결하고, 원래 원호의 반지름과
먼 쪽 끝을 유지합니다. `Chamfer`는 두 직선 사이를 모따기합니다.
예를 들어 `Line 5 0 0 0 0 0`과 `Line 0 5 0 0 0 0`을 선택하면
`Fillet 1`은 반지름 1의 접선 원호를, `Chamfer 1 2`는 교점에서
각각 1과 2만큼 떨어진 두 점을 잇는 직선을 삽입합니다. 거리 두 개는
노드의 위→아래, 같은 높이에서는 왼쪽→오른쪽 순서에 적용됩니다.
필요한 만큼 직선을 자르거나 연장하고, 접점과 먼 쪽 끝은 보존합니다.
결과는 편집 가능한 복합 곡선이며 입력 직선의 미리보기는 숨깁니다.
`Fillet 1 0.001` 또는 `Chamfer 1 2 0.001`로 모델 단위 평면 공차를 지정할 수 있습니다.

`Rectangle 4 3`으로 만든 사각형에 `FilletCorners 0.5`를 실행하면 네 코너에
반지름 0.5의 접선 원호가 생깁니다. 입력이 닫혀 있으면 결과도 닫히며, 열린 폴리라인의
양 끝은 제자리에 남습니다. 3차원 폴리라인은 코너마다 두 인접 직선이 이루는 평면에서
원호를 만듭니다. 인접 코너의 원호가 겹치면 더 작은 반지름을 사용해야 합니다.

`Extend 2 end`는 열린 곡선의 끝을 2만큼 연장합니다. `start`로 시작점,
`both`로 두 끝을 각각 지정한 거리만큼 연장할 수 있습니다. 직선과 폴리라인은
끝 세그먼트의 방향을 유지하고, 원호는 반지름을 유지합니다. 복합 곡선은 끝
세그먼트를 연장하며 NURBS 끝에는 접선 방향의 직선을 붙입니다.

Loft의 단면 순서는 노드 위치의 위→아래, 같은 높이에서는 왼쪽→오른쪽입니다.
예를 들어 `Circle 2` → `Copy 0 0 5`로 두 단면을 만들고 두 출력 노드를 함께 선택한 뒤
`Loft`를 실행합니다. 필요하면 단면 노드 위치 또는 곡선 방향을 조정합니다.

`Sweep1`은 레일과 단면이 만나는 위치를 따라 단면을 정렬합니다. 예를 들어
`Line 0 0 0 0 0 5`와 `Line 0 0 0 3 0 0`을 만든 뒤 두 노드를 선택하고
명령 창에서 첫 번째 선을 레일로 지정합니다. `Sweep1 32 0.001`은 레일과 단면에
각각 32개의 기본 분할과 모델 단위 접촉 공차 0.001을 사용합니다.
그래프에서 두 분할 수를 따로 지정할 수 있습니다. 단면마다 레일과 한 점에서 만나야
하며, 여러 단면은 모두 열려 있거나 모두 닫혀 있어야 합니다. 열린 단면끼리는 접점이
모두 끝점에 있거나 모두 내부에 있어야 합니다.

`Sweep2`는 두 열린 레일을 메시의 양쪽 경계로 사용합니다. 예를 들어
`Line 0 0 0 0 5 0`과 `Line 3 0 0 4 5 0`을 레일로, `Line 0 0 0 3 0 0`을
단면으로 만든 뒤 세 노드를 선택합니다. 명령 창에서 두 레일을 지정하고
`Sweep2 32`를 실행합니다. 열린 단면의 양 끝이 각각 레일에 닿아야 하며
여러 단면의 접점 순서가 두 레일에서 일치해야 합니다. 단면은 레일 사이 폭에 맞춰 커지거나 작아집니다.

원형 배열은 회전축에서 떨어진 형상으로 시작합니다. 예를 들어 `Circle 1` →
`Move 5 0 0` → `ArrayPolar 6 360`이면 원 6개가 축 둘레에 배치됩니다.
회전면은 `Line 3 0 0 3 0 5` → `Revolve 360`처럼 축 옆의 세로 단면을 사용합니다.
이 예에서 `Cap`을 이어 실행하면 원통 양 끝이 막힙니다. 각 개구부는 다른 경계와
겹치지 않는 평면 루프여야 합니다. `Cap 0.001`로 모델 단위 공차를 지정할 수 있으며,
결과 메시에서 캡과 기존 면은 경계 정점을 공유합니다.

`OffsetMesh 0.5`는 선택한 메시의 공유 꼭짓점을 정리하고 각 꼭짓점을 법선 방향으로
0.5만큼 이동합니다. 음수를 입력하면 반대 방향으로 이동합니다. `OffsetMesh 0.5 1`은
열린 경계에 옆면을 붙여 원본 면과 오프셋 면을 닫힌 메시로 연결합니다.
세 번째 인수로 정점 용접 공차를 지정합니다. 솔리드 생성은 자체 교차와 뒤집힘이 없는
결과만 허용하며, 입력 메시당 최대 4,096개 삼각형을 처리합니다.

`ProjectToCPlane`은 현재 뷰의 작업 평면에 투영합니다. `ProjectToCPlane xy`는
`Point 2 3 4`를 세계 XY 평면의 `2 3 0`으로 투영하며 `xz`와 `yz`도 선택할 수
있습니다. 실행할 때 사용한 평면의 원점과 법선이 그래프에 기록됩니다. 기울어진 원은
투영된 타원의 정확한 유리 NURBS 형상을 유지합니다. 메시는 정점을 투영하고 면 연결을 유지합니다.

`Project`는 점 또는 곡선과 대상 메시를 함께 선택한 상태에서 실행합니다. 명령 창에서
대상 메시를 지정합니다. `Project 0 0 -1`은 아래쪽으로, `Project 0 0 1`은 위쪽으로
투영합니다. 기본 방향은 아래쪽이며, 겹치는 면이 있다면 지정한 방향에서 만나는 면마다
투영 결과를 생성합니다. 직선과 폴리라인은 메시 삼각형 경계에서 정확히 자르고, 매끄러운
곡선은 표본을 사용합니다. `Project 0 0 -1 128`로 표본 수를 늘릴 수 있습니다.

`Pull`은 지정된 방향 대신 대상 메시의 가장 가까운 위치를 사용합니다. 점 또는 곡선과
대상 메시를 함께 선택하고 명령 창에서 메시를 지정합니다. 곡선 결과는 가까운 표면점을
연결한 폴리라인이며, 결과가 서로 연결되지 않은 메시 부분으로 이동하면 분리합니다.
`Pull 128`로 곡선 표본 수를 늘릴 수 있습니다.

`Box 2 2 2`를 만든 뒤 `Section 1 z`를 실행하면 Z 좌표 1의 단면이 생성됩니다.
상자를 다시 선택하고 `Contour 1 z`를 실행하면 Z 좌표 0, 1, 2의 단면을 얻습니다.
축은 `x`, `y`, `z` 중 선택할 수 있고 기본값은 `z`입니다. 노드에서 임의 방향의
절단 평면을 연결할 수 있습니다. 메시마다 삼각형 8,192개, `Contour`는 절단 평면
64개까지 처리합니다. 원본 메시를 유지하며, 절단 평면과 겹치는 면에서는 외곽선이 생성됩니다.

`Scale1D 2 x`는 X 방향만 두 배로 늘리고, `Scale2D 2 xy`는 X·Y 방향을 함께
늘립니다. `ScaleNU 2 3 1`은 X·Y·Z 배율을 각각 지정합니다. 기준점은 기본적으로
원점이며, `Scale1D 2 x 5 0 0`처럼 마지막에 XYZ 좌표를 추가할 수 있습니다.
0은 선택한 방향으로 형상을 평탄화하고 음수는 해당 방향을 뒤집습니다.
비균일 배율로 타원이 된 원과 호는 유리 NURBS 곡선으로 저장됩니다. `Scale Axes`
컴포넌트에 임의 방향의 평면을 연결하면 그 평면의 좌표축을 기준으로 조절할 수 있습니다.

`Rotate3D 1 2 3 1 3 3 90`은 두 좌표를 지나는 축을 따라 오른손 방향으로
90도 회전합니다. `Mirror 3Point 2 0 0 2 1 0 2 0 1`은 세 좌표가 정하는 평면
`X = 2`를 기준으로 대칭합니다. 두 명령 모두 끝에 `copy`를 추가하면 원본도 표시합니다.

`Twist 0 0 0 0 0 10 90`은 선택한 곡선과 메시를 Z축을 따라 비틉니다. 축의 시작점 높이에서는
90도, 끝점 높이에서는 0도로 회전하며, 축의 양 끝을 지나서도 같은 비율로 회전량이 변합니다.
회전량이 일정한 단면의 원·호·NURBS는 곡선 유형을 유지합니다. 여러 단면에 걸친 곡선은
편집 가능한 폴리라인으로 바뀌며, 메시 면은 회전량 차이가 큰 모서리에서 분할됩니다.
`copy`를 추가하면 원본도 표시합니다.
[Rhino Twist 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/twist.htm)

`Taper 0 0 0 0 0 10 2 1`은 Z축 시작점의 단면 크기를 유지하고, 끝점에서는
시작 거리 2와 끝 거리 1의 비율에 따라 단면을 절반으로 줄입니다. 축을 따라 단면 배율은
선형으로 변합니다. 형상이 놓인 전체 구간에서 단면 배율이 양수여야 합니다. 단면의
곡선은 유형을 유지하고, 비스듬한 직선은 정확한 2차 스플라인으로 바뀝니다.
`copy`를 추가하면 원본도 표시합니다.
[Rhino Taper 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/taper.htm)

`Bend 0 0 0 0 0 10 1 0 0 45`는 `(0,0,0)`에서 `(0,0,10)`까지의 척추선을
`(1,0,0)` 방향으로 45도 굽힙니다. 척추선의 길이는 원호의 길이로 유지되며, 메시 단면은
원의 중심을 향하도록 함께 회전합니다. 척추선과 나란한 직선은 원호가 됩니다. 같은 단면의
직선·원·호·NURBS는 곡선 유형을 유지합니다. 여러 단면에 걸친 곡선은 편집 가능한
폴리라인으로 바뀝니다.
`copy`를 추가하면 원본도 표시합니다.
[Rhino Bend 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/bend.htm)

`Shear 0 0 0 1 0 0 30`은 XY 작업 평면에서 X축을 양의 Y축 방향으로
30도 기울입니다. 원점과 기준점은 월드 XYZ 좌표이며, 각도에 따라 기준 방향에
수직인 단면을 평행 이동합니다. 기본값은 활성 작업 평면이고, `World`를
추가하면 월드 XY를 사용합니다. `Rigid`는 형상의 크기와 방향을 유지하며
중심만 옮기고, 마지막에 `Copy`를 추가하면 원본을 함께 표시합니다.
[Rhino Shear 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/shear.htm)

`Stretch 0 0 1 0 0 3 2`는 선택한 곡선과 메시에서 Z=1부터 Z=3까지의
구간을 두 배로 늘입니다. 시작점 이전에는 제자리를 유지하며, 끝점 이후는
형태를 유지한 채 이동합니다. `Length`를 추가하면 배율 대신 늘어난 구간의
길이를 지정합니다. 직선, 폴리라인, 원과 원호는 경계에서 정확히 나뉘며, 여러
구간에 걸친 일반 스플라인은 편집 가능한 폴리라인으로 생성됩니다. `Rigid`는
각 형상의 중심만 옮기고, 마지막에 `Copy`를 추가하면 원본을 함께 표시합니다.
[Rhino Stretch 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/stretch.htm)

`Cage 0 0 0 2 2 2`는 두 대각 꼭짓점을 기준으로 독립적인 상자 케이지를 만듭니다.
객체를 선택한 상태에서 `Cage`만 입력하면 선택 범위를 사용합니다. 상자 모서리는
뷰포트에서 제어용으로 표시되며, DXF와 CAD 내보내기에는 모델 형상만 포함됩니다.

`CageEdit`는 선택한 곡선과 메시의 월드 경계 상자에 여덟 개 제어점을 연결합니다.
그래프에 추가된 제어점의 X, Y, Z 슬라이더를 움직이면 형상이 함께 변형됩니다.
제어점 이동이 선형이면 곡선 형식을 유지하고, 비선형으로 변형되는 직선은 정확한
3차 스플라인으로, 일반 곡선은 편집 가능한 폴리라인으로 생성합니다.
`CageEdit 8 0 0 1`은 여덟 번째 제어점을 Z 방향으로 1만큼 옮긴 상태에서
시작합니다. 제어점 순서는 `000, 100, 010, 110, 001, 101, 011, 111`이며,
각 숫자는 해당 축의 낮은 쪽 또는 높은 쪽을 뜻합니다. 마지막에 `Copy`를
추가하면 원본을 함께 표시합니다.
`CageEdit 8 0 0 1 Rigid`는 각 객체의 경계 상자 중심을 옮기고 그 지점의 케이지
방향에 맞춰 회전합니다. 곡선 길이와 메시의 형상은 유지됩니다. 원본도 함께
표시하려면 `Rigid Copy`를 명령 끝에 입력합니다.
독립 케이지 또는 기존 케이지 결과 한 개와 새 곡선이나 메시를 함께 선택하고 `CageEdit Reuse`를
실행하면 같은 제어점에 새 객체를 연결합니다. 이후 제어점을 옮기면 연결된 모든
객체가 갱신됩니다. `Reuse` 뒤에 `Rigid`나 `Copy`를 추가할 수 있습니다.
`CageEdit Reuse Local 2`는 상자 안에 변형을 전부 적용하고, 바깥에서는 상자로부터
거리가 2가 될 때까지 변형량을 부드럽게 줄입니다. `Local 2 Rigid`는 각 객체 중심에서
변형량을 계산하면서 객체의 길이와 모양을 유지합니다. 감쇠 구간을 통과하는 곡선은
편집 가능한 폴리라인으로 저장됩니다.
케이지나 케이지 결과를 선택하고 `CagePointsOn`을 실행하면 뷰포트에 제어점과 상자 모서리가
표시됩니다. 제어점을 드래그하면 현재 뷰의 깊이를 유지하면서 연결된 형상이 갱신됩니다.
`CageEdit Point 8 2 2 3.5`로 여덟 번째 점의 XYZ 위치를 직접 입력할 수 있습니다.
제어점을 숨기려면 `PointsOff`를 실행합니다.
[Rhino CageEdit 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/cageedit.htm)

케이지 결과를 선택하고 `SelControls`를 실행하면 연결된 제어점이 그래프에서
선택됩니다. 제어점을 선택하고 `SelCaptives`를 실행하면 같은 케이지에 연결된
형상을 선택합니다. 선택을 비운 상태에서도 활성 케이지의 제어점 또는 결과를
찾을 수 있습니다.

케이지 결과나 제어점을 선택하고 `ExtractOriginalCaptives`를 실행하면 연결된
입력의 변형 전 형상을 원래 위치와 레이어에 독립 객체로 복사합니다. 케이지와
변형 결과의 연결은 유지됩니다.
[Rhino ExtractOriginalCaptives 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/cageedit.htm#ExtractOriginalCaptives)

케이지 결과를 선택하고 `ReleaseFromCage`를 실행하면 현재 형상을 독립
객체로 저장합니다. 같은 객체를 참조하는 후속 그래프 연결과 레이어를 유지합니다.
실행 취소하면 케이지와의 연결을 복원할 수 있습니다.
[Rhino ReleaseFromCage 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/cageedit.htm#ReleaseFromCage)

`Flow`는 기준 직선과 목표 곡선의 시작 방향을 맞추고, 기준 직선을 따라 떨어진
거리에 해당하는 목표 곡선 위치로 곡선과 메시를 옮깁니다. 두 안내 곡선과 변형할 형상을
함께 선택한 뒤 명령 창에서 기준 직선과 목표 곡선을 차례로 지정합니다. 목표는
직선, 원호, 원 또는 매끄러운 스플라인을 지원합니다. `Stretch`는 기준 직선의
길이를 목표 곡선 전체에 맞추고, `Rigid`는 각 형상의 중심을 기준으로 크기와
형태를 유지합니다. 단면 곡선은 원이나 스플라인 형태를 유지하고, 기준선과 나란한
직선은 원 또는 원호를 따라 정확한 호로 변형됩니다. 여러 단면에 걸쳐 변형되는
곡선은 편집 가능한 폴리라인으로 생성됩니다. 마지막에 `Copy`를 추가하면 원본을 함께 표시합니다.
[Rhino Flow 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/flow.htm)

`OrientOnCrv 0 0 0 0.5`는 기준점 `(0,0,0)`을 안내 곡선 전체 길이의
중간 위치에 옮기고, 활성 작업 평면의 X축을 현지 접선 방향에 맞춥니다.
안내 곡선과 옮길 객체를 선택한 뒤 명령 창에서 안내 곡선을 지정합니다.
`Perpendicular`는 작업 평면의 법선을 곡선 방향에 맞추고, `Flip`은
접선 방향을 뒤집습니다. `Rotate` 뒤에 각도를 지정해 축을 기준으로 회전할
수 있으며, 마지막에 `Copy`를 추가하면 원본을 함께 표시합니다.
[Rhino OrientOnCrv 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/orientoncrv.htm)

`OrientOnSrf 0 0 0 3 1 1`은 기준점 `(0,0,0)`을 대상 메시에서
월드 점 `(3,1,1)`에 가장 가까운 위치에 놓고, 활성 작업 평면의 법선을
해당 삼각형의 법선에 맞춥니다. 대상 메시와 객체를 선택한 뒤 명령 창에서
대상을 지정합니다. `Smooth`를 추가하면 가까운 삼각형의 꼭짓점 법선을
보간해 곡면을 따라 부드럽게 정렬합니다. `Flip`은 법선을 뒤집고, `Rotate`
뒤에 각도를 지정하면 법선을 축으로 회전합니다. `Scale` 뒤에 동일 비율을 지정할 수
있으며, 마지막에 `Copy`를 추가하면 원본을 함께 표시합니다.
[Rhino OrientOnSrf 공식 도움말](https://docs.mcneel.com/rhino/8/help/en-us/commands/orientonsrf.htm)


`Orient 0 0 0 1 0 0 5 0 0 5 2 0`은 첫 기준점을 `(5, 0, 0)`으로 옮기고,
기준 X 방향을 목표 Y 방향에 맞춥니다. 기본 `3d` 모드는 목표점 사이 길이에 맞춰
균일 배율을 적용합니다. `1d`는 기준 방향만 조절하고 `none`은 원래 크기를 유지합니다.

`Orient3Pt 0 0 0 1 0 0 0 1 0 5 0 0 5 1 0 5 0 1`은 기준점 세 개가 이루는
평면을 목표점 세 개의 평면에 정렬합니다. 세 번째 점은 평면 방향을 정합니다.
기본 모드는 크기를 유지하며, `3d`를 추가하면 각 세트의 첫 두 점 사이 길이에 맞춰
균일 배율을 적용합니다. 두 명령 모두 `copy`를 추가하면 원본을 함께 표시합니다.

`DupBorder`는 인접한 면이 하나인 메시 에지를 이어 외곽선과 개구부를 복제합니다.
`Make2D`는 선택한 메시의 가시 경계, 꺾인 모서리, 윤곽선을 직교 투영합니다.
기본 도면은 가려진 구간과 평면 내부의 삼각형 대각선을 생략합니다.
`Make2D Hidden 10 0 World`는 가려진 구간을 별도 직선 목록으로 만듭니다.
가시선과 겹치는 숨은선은 정리되며 현재 레이어를 바꿔 두 종류를 구분할 수 있습니다.
기본 시점은 현재 작업 평면의 법선 방향입니다. `World`를 끝에 붙이면 월드 XY 기준 평면도를 얻습니다.
`View`는 현재 뷰포트의 오른쪽과 위쪽 방향을 도면에 사용합니다.
평행 뷰에서는 화면을 이동하거나 확대해도 도면 위치와 배율이 유지됩니다.
투시 뷰에서는 시점에서 멀리 있는 형상이 작아지고 초점 거리에 있는 형상이 모델 배율로 표시됩니다.
`Make2D 10 0 World`는 투영한 도면을 월드 XY에서 X 방향으로 10만큼 옮깁니다.
`Make2D 10 20 FirstAngle`과 `Make2D 10 20 ThirdAngle`은 정면도, 평면도, 측면도, 등각도를 배치합니다.
좌표는 정면도의 왼쪽 아래 모서리를 지정하며, 각 투영은 같은 모델 배율을 사용합니다.
`Hidden`을 같은 배치 및 좌표와 함께 사용하면 숨은선을 같은 위치에 겹칠 수 있습니다.
결과는 원본 메시와 연결된 편집 가능한 직선 목록입니다. 입력은 메시 32개와 삼각형 12,000개까지 지원합니다.

`ExtractWireframe`은 경계와 꺾인 모서리를 각각 직선으로 꺼냅니다. 면 사이 각도가 1도
미만인 내부 에지는 기본값에서 생략하며, `all`을 추가하면 삼각분할 대각선도 포함됩니다.
두 명령 모두 원본 메시를 남기며 삼각형 8,192개까지 처리합니다.

`SrfControlPtGrid 3 2 2 1`은 U 방향 점 3개, V 방향 행 2개를 차수 2와 1로 계산해
곡면 메시를 만듭니다. 그래프에서 한 행씩 왼쪽에서 오른쪽으로 점 노드를 배치해 선택하거나,
명령 뒤에 XYZ 좌표를 같은 순서로 입력하세요. 설치형 앱의 **CAD Tools → Control Point Grid**에서
같은 제어점으로 편집 가능한 NURBS 면을 만들 수 있습니다.

`SrfPtGrid 4 3 3 2`는 점을 배치하는 순서와 입력 방식이 같으며, 만들어진 곡면이
입력점 12개를 모두 통과합니다. 각 입력점은 결과 메시의 꼭짓점에 포함됩니다.

`Rectangle 4 3` → `Explode` → `EdgeSrf 32`를 실행하면 사각형의 네 변을 따라가는
메시를 만듭니다. 두 곡선에는 양쪽 끝을 잇는 직선 두 개를 추가합니다. 세 곡선이 닫힌
테두리를 이루면 한쪽이 꼭짓점으로 모이며, 열린 사슬이면 남은 변을 직선으로 잇습니다.
`EdgeSrf 48 0.01`로 방향별 분할 수와 경계의 끝점 공차를 지정할 수 있습니다.

`Distance 0 0 0 3 4 0`은 두 점 사이의 거리 5를 출력합니다. 점 노드 두 개를
선택한 뒤 좌표 없이 `Distance`를 실행할 수도 있습니다. `Angle`은 두 선의 시작점과
끝점을 각각 XYZ로 받아 각도를 도 단위로 출력합니다. `Radius 0.5`는 선택 곡선의
중간 매개변수에서 곡률 반지름을 계산합니다. 매개변수는 0에서 1까지 입력하며
직선에서는 반지름이 무한대이며 꺾인 지점에는 곡률 반지름이 정의되지 않습니다.

`Ellipse 5 3`은 X·Y 반축이 5와 3인 타원입니다. `Polygon 6 5`는 꼭짓점이
반지름 5의 원에 닿는 정육각형을 만듭니다. `Polygon 6 5 circumscribed`에서는
변의 중점이 그 원에 닿습니다. 두 명령 모두 끝에 XYZ 중심 좌표를 추가할 수 있습니다.

`Circle3Pt 1 0 0 0 1 0 -1 0 0`은 입력한 세 점을 지나는 원을 만듭니다.
`Arc3Pt`에 같은 좌표를 입력하면 첫 점에서 시작해 두 번째 점을 지나 세 번째 점에서
끝나는 호를 만듭니다. 세 점은 일직선 위에 있지 않아야 합니다.

**OBJ…**에서 현재 미리보기가 켜진 메시들을 하나의 OBJ로 저장할 수 있습니다.
설치형 앱은 새 파일 경로를 입력하고 **Save OBJ**, 웹 앱은 **Download OBJ**를 누릅니다.
곡선과 점은 OBJ 내보내기에 포함되지 않으므로 먼저 돌출·파이프·평면으로 만드세요.
**File → Import OBJ mesh…**를 사용하거나 OBJ 파일을 끌어놓으면 파일의 다각형 면을
삼각 메시로 가져옵니다. 가져오기에는 정점 위치와 면만 사용되며 한 번에 실행 취소할 수 있습니다.
**STL…**에서는 같은 표시 메시를 STL로 저장합니다. **Binary** 또는 **ASCII**를 선택하고
설치형 앱의 **Save STL**이나 웹 앱의 **Download STL**을 사용합니다. STL에는 단위 정보가
없으므로 다른 도구에서 가져올 때 모델과 같은 단위를 선택합니다.
**File → Import STL mesh…**에서 바이너리 또는 ASCII STL을 열거나 작업 창으로
끌어놓으면 현재 작업 공간에 편집 가능한 메시가 추가됩니다. 파일 좌표는 그대로 사용하며,
가져오기는 한 번의 실행 취소로 되돌릴 수 있습니다.
**File → Import DXF drawing…**을 선택하거나 ASCII DXF 파일을 끌어놓으면 모델 공간의
점·직선·원·호·타원과 타원 호·2D 및 3D 폴리라인·제어점 기반 NURBS 스플라인·일반 텍스트·기본 정렬·회전·반지름·지름·좌표·3점 및 두 직선 각도 치수를 해당 레이어에 추가합니다. 여러 줄 텍스트는 왼쪽 위, 한 줄 텍스트는 왼쪽 기준선에 맞춰 배치합니다.
치수는 측정점과 치수선 위치를 보존합니다. 일반 텍스트가 연결된 직선 지시선도 편집할 수 있습니다.
솔리드 `HATCH`는 Normal, Outer, Ignore 섬 스타일을 지원합니다. 닫힌 폴리라인
경계와 직선·원호·타원 호·제어점 기반 스플라인 경계를 읽어 원본 레이어의 평면 메시로
가져옵니다. 내부 구멍, 높이와 경계 평면을 보존하고 곡선 경계를 메시 정밀도에 맞춰 분할합니다.
패턴 `HATCH`는 연속선, 파선, 점을 경계와 구멍에 맞춰 자른 묶음으로 가져옵니다.
각 선 패턴의 배치, 각도, 간격과 파선의 시작 위치를 유지합니다. 파일 단위는 밀리미터로 변환하며,
지원 범위 밖의 개체 수는 가져오기 결과에 표시합니다.
새로 추가되는 레이어에는 DXF의 트루 컬러 또는 색상 인덱스를 적용합니다. 꺼져 있거나
동결된 레이어는 숨긴 상태로 가져옵니다. 같은 이름이 있으면 현재 도면의 레이어를 사용합니다.
[Autodesk HATCH 공식 도움말](https://help.autodesk.com/cloudhelp/2024/ENU/AutoCAD-DXF/files/GUID-C6C71CED-CE0F-4184-82A5-07AD6241F15B.htm)
[Autodesk DXF 패턴 데이터 공식 도움말](https://help.autodesk.com/cloudhelp/2016/ENU/AutoCAD-DXF/files/GUID-7C05C0EC-B0FB-4A86-A164-B9E5C6C03990.htm)
[Autodesk 파선 해치 패턴 공식 도움말](https://help.autodesk.com/cloudhelp/2022/ENU/AutoCAD-Customization/files/GUID-B67FADB9-0F10-4536-ABC4-BB7D8BDDF5B1.htm)
[Autodesk DXF 레이어 테이블 공식 도움말](https://help.autodesk.com/cloudhelp/2021/ENU/AutoCAD-DXF/files/GUID-D94802B0-8BE8-4AC9-8054-17197688AFDB.htm)
**File → Export DXF drawing…**은 표시되는 점·곡선·평면 채우기·평면 텍스트·지원되는
치수를 밀리미터 단위 ASCII DXF에 저장합니다. DXF가 지원하는 종횡비의 완전한 타원은
편집 가능한 `ELLIPSE`로 기록하고, 잘린 타원 호는 유리 `SPLINE`으로 보존합니다. 경계가 닫힌 평면 메시를 솔리드
`HATCH`로 기록하며, 내부 구멍과 레이어를 보존합니다. 레이어 색은 DXF 트루 컬러로 기록합니다.
가져온 패턴 해치의 선과 점은 각각
`LINE`과 `POINT`로 저장합니다. 지시선은 글자가 연결된
`LEADER`로 기록합니다. 정렬·회전·반지름·지름·좌표·각도 치수는 측정값을 편집할 수 있는
`DIMENSION` 개체로 기록되며 치수선과 라벨은 대응 블록에 저장합니다. 평면 텍스트는 위치·방향·높이·한글·줄바꿈을 보존하며,
가로와 세로 축척이 같고 두 축이 직각인 주석을 `MTEXT`로 기록합니다. 기존 `TEXT`
개체를 편집하면 다시 `TEXT`로 내보내며, 기준선 위치와 문자 너비 비율을 보존합니다.
[Autodesk DIMENSION 공식 도움말](https://help.autodesk.com/cloudhelp/2023/ENU/AutoCAD-DXF/files/GUID-239A1BDD-7459-4BB9-8DD7-08EC79BF1EB0.htm)
[Autodesk TEXT 공식 도움말](https://help.autodesk.com/cloudhelp/2023/ENU/AutoCAD-DXF/files/GUID-62E5383D-8A14-47B4-BFC4-35824CAE8363.htm)
[Autodesk MTEXT 공식 도움말](https://help.autodesk.com/cloudhelp/2025/KOR/AutoCAD-DXF/files/GUID-5E5DB93B-F8D3-4433-ADF7-E92E250D2BAB.htm)
프로젝트 정의는 **File → Save .mantis as… / Ctrl·⌘+S**로 별도 보관할 수 있습니다.
**Open .mantis… / Ctrl·⌘+O** 또는 파일 끌어놓기로 다시 엽니다.
웹에서는 업로드·다운로드, 설치형 앱에서는 파일 선택창을 사용합니다.
파일에는 미커밋 작업·복구 목록도 포함되며 이전 워크스페이스는 유지됩니다.

**CAD…**에서 파일 호환과 B-rep 연산을 사용할 수 있습니다.
기본 앱의 `MeshBooleanUnion`, `MeshBooleanDifference`, `MeshBooleanIntersection`,
`MeshBooleanSplit`, `MeshTrimPlane`, `MeshSplitPlane` 명령은 아래 예제를 참고하세요.
[메시 연산 입력 예제](INTEROP.md#기본-앱의-메시-연산)

CATIA식 모델 탐색·주요 치수 편집과 Alias식 제브라·곡선 품질 도구의 사용법은
[설계·형상 품질 도구](DESIGN_QUALITY.md)에 정리했습니다.

## 뷰포트 방향

뷰포트 도구 모음의 `Perspective` 메뉴에서 `Top`, `Bottom`, `Front`, `Back`,
`Right`, `Left`를 선택하면 월드 좌표축에 정렬된 정투영으로 전환합니다. 정투영에서
드래그하면 뷰를 이동하고, 스크롤로 확대·축소하며 `F`로 전체 형상을 맞춥니다.
방향과 확대 상태는 현재 기기의 작업공간에 저장됩니다.

`Plan`은 현재 작업 평면을 위에서 내려다보는 정투영으로 전환합니다.
`SetView CPlane Front` 또는 뷰포트 방향 메뉴의 **CPlane → Front**는 현재 투영 방식을
유지하면서 작업 평면의 앞쪽을 보여 줍니다. `Top`, `Bottom`, `Back`, `Right`, `Left`도
같은 방식으로 지정할 수 있습니다.
[Rhino SetView](https://docs.mcneel.com/rhino/8/help/en-us/commands/plan.htm)

`CPlane 3Point 0 0 1 1 0 1 0 1 2`는 세 세계 좌표를 원점, X축 위의 점,
Y축 쪽의 점으로 사용해 현재 뷰의 작업 평면을 설정합니다. 그리드와 그리기 도구는
이 평면을 따릅니다. `CPlane origin x y z`는 축을 유지한 채 원점을 옮기고,
`CPlane reset`은 현재 뷰의 기본 작업 평면을 복원합니다. 각 뷰의 작업 평면은
현재 기기의 작업공간에 저장됩니다.

| 명령 | 동작 |
| --- | --- |
| `CPlane World Front`, `CPlane View` | 지정한 세계 평면이나 현재 카메라 화면에 평행하게 정렬 |
| `CPlane Elevation 2`, `CPlane Through 0 0 5` | 현재 Z축 방향으로 이동하거나 지정한 세계 좌표를 지나도록 이동 |
| `CPlane XAxis 0 0 0 1 0 0`, `CPlane ZAxis 0 0 0 0 1 1` | 첫 점을 원점으로 두고 둘째 점으로 X축 또는 Z축 방향 지정 |
| `CPlane Vertical 0 0 0 1 0 0` | 두 점으로 방향을 잡고 현재 작업 평면에 수직인 평면 설정 |
| `CPlane Rotate 45` | 현재 Z축으로 회전. 회전 각도 뒤에 두 XYZ 점을 붙이면 그 두 점을 잇는 축으로 회전 |
| `CPlane Curve 0.25` | 선택한 곡선의 0~1 매개변수 위치에서 접선에 수직인 평면 설정. 기본값은 0.5 |
| `CPlane Object` | 선택한 원·호의 중심과 시작 방향 또는 평면 표면의 면적 중심과 법선에 정렬 |
| `CPlane Object Face` | 메시를 하나 선택한 뒤 보이는 삼각형 면을 클릭해 그 면의 중심과 법선에 정렬 |
| `CPlane Undo`, `CPlane Redo` | 현재 뷰의 작업 평면 변경을 취소하거나 다시 적용 |
| `CopyCPlaneToAll` | 현재 작업 평면의 원점과 축을 모든 뷰에 복사 |
| `CPlane All 2 3 4`, `CPlane Through All 2 3 4` | 모든 뷰의 원점을 지정한 좌표로 옮기거나 각 평면이 지정 좌표를 지나도록 이동 |

[Rhino CPlane](https://docs.mcneel.com/rhino/8/help/en-us/commands/cplane.htm)

뷰포트의 `Select` 메뉴에서 점·선·폴리라인·사각형·원을 그릴 수 있습니다.
`Polyline`은 꼭짓점을 클릭한 뒤 `Enter`로 끝내거나 첫 꼭짓점을 다시 클릭해 닫습니다.
`Rectangle`은 서로 마주 보는 두 꼭짓점을 클릭하고, `Circle`은 중심과 반지름을
차례로 지정합니다. `Snap to grid`는 그리드의 한 단위 간격에 맞추고,
`Snap to endpoints`는 보이는 점이나 열린 곡선의 끝점에 맞춥니다. `Esc`로 취소할 수
있고 결과는 일반 명령과 같은 편집 및 실행 취소를 지원합니다.

`Curve midpoints`는 곡선 또는 폴리라인·복합 곡선의 각 구간에 커서를 가까이 두면
길이의 중간점에 맞춥니다. `Curve centers`는 원·호·타원이나 닫힌 평면 폴리라인의
중심 또는 윤곽 가까이에서 중심을 잡습니다. 폴리라인의 중심은 꼭짓점 좌표를 평균합니다.

`Grid 0.5`는 그리드 선과 스냅의 간격을 모두 0.5로 바꿉니다.
`Grid lines 2`와 `Grid snap 0.25`로 따로 설정할 수 있습니다. `F7`이나
`Grid hide`·`Grid show`로 그리드를 숨기거나 다시 표시합니다.
[Rhino Grid](https://docs.mcneel.com/rhino/8/help/en-us/documentproperties/grid.htm)

`Ortho` 버튼이나 `F8`을 누르면 선과 폴리라인의 다음 구간을 마지막 점에서
일정한 각도 간격으로 제한합니다. 기본값은 90도이며 `OrthoAngle 30`처럼 지정할 수
있습니다. `Shift`를 누르는 동안 직교 모드가 일시적으로 반전되고, 점·끝점·중간점·중심
스냅은 원래 좌표를 우선 사용합니다. 설정은 현재 기기의 작업공간에 저장됩니다.
[Rhino Ortho](https://docs.mcneel.com/rhino/8/help/en-us/commands/ortho.htm)

[Rhino Line](https://docs.mcneel.com/rhino/8/help/en-us/commands/line.htm) ·
[Rhino Object snaps](https://docs.mcneel.com/rhino/8/help/en-us/user_interface/object_snaps.htm)

명령창에서도 `Polyline closed` 다음에 꼭짓점 좌표를 입력해 닫힌 폴리라인을
만들 수 있습니다. `Circle 2 -2 5 1 0 1 0`은 중심 `(-2, 5, 1)`, 법선 `(0, 1, 0)`,
반지름 2의 원을 만듭니다.

## Grasshopper식 노드

캔버스 추가 메뉴에서 이름 또는 카테고리로 컴포넌트를 검색하고 출력 포트를 입력 포트에 연결합니다.
현재 빌드가 제공하는 컴포넌트와 포트 목록은 `mantis-cli catalog`로 확인할 수 있습니다.

| 새 컴포넌트 ID | 기능 |
|---|---|
| `curve_comb` | 곡률 빗살·곡률 값·샘플 유효성 출력 |
| `curve_continuity` | 끝→시작의 거리·접선·곡률 차이와 G0/G1/G2 공차 판정 |
| `blend_curve` | 두 곡선의 끝→시작을 잇는 3차 접선 블렌드 |
| `rectangle` | 평면·너비·높이로 닫힌 사각형 곡선 생성 |
| `end_points` | 곡선의 시작점·끝점 출력 |
| `offset_curve` | 평면에서 부호 있는 거리와 코너 방식으로 곡선 복제 |
| `offset_mesh` | 부호 있는 거리만큼 메시 꼭짓점을 법선 방향으로 이동하고 선택적으로 옆면 생성 |
| `rebuild_curve` | 제어점 수·차수를 지정한 NURBS 근사 곡선과 표본 편차 출력 |
| `refit_curve` | 허용오차와 차수를 지정한 NURBS 근사 곡선과 독립 표본 편차 출력 |
| `surface_control_grid` | U·V별 점 개수·차수와 제어점 격자로 곡면 메시 생성 |
| `surface_point_grid` | U·V별 점 개수·차수와 입력점을 사용해 보간 곡면 메시 생성 |
| `area_centroid` | 메시 또는 닫힌 평면 곡선의 면적 중심과 면적 출력 |
| `intersect_curves` | 곡선 쌍의 교차점과 겹치는 구간 출력 |
| `split_with_cutters` | 대상 곡선을 다른 곡선과의 교차점에서 분할 |
| `trim_with_cutters` | 대상 곡선의 매개변수로 선택한 구간 제거 |
| `subcurve` | 0~1 매개변수의 지정 구간 추출 |
| `split_curve` | 지정 매개변수의 앞뒤 구간을 목록으로 출력 |
| `join_curves` | 공차 안에서 끝점을 연결하고 나머지 곡선을 함께 출력 |
| `join_meshes` | 위치와 법선을 유지하면서 메시를 한 객체로 결합 |
| `split_disjoint_mesh` | 같은 모서리를 공유하는 메시 조각을 목록으로 출력 |
| `mesh_boolean_split` | 대상 메시를 절단 메시 외부와 내부의 두 닫힌 부분으로 출력 |
| `rebuild_mesh_normals` | 현재 면 방향을 기준으로 꼭짓점 법선 재계산 |
| `unify_mesh_normals` | 연결된 삼각형의 면 방향을 통일하고 꼭짓점 법선 재계산 |
| `explode_curves` | 편집 가능한 세그먼트 목록 출력 |
| `reverse_curve` | 곡선 종류를 유지하면서 방향 반전 |
| `flip_geometry` | 곡선 방향 또는 메시 면과 꼭짓점 법선 반전 |
| `array_linear` | 원본부터 일정 벡터 간격으로 형상 복제 |
| `array_polar` | 평면 원점·법선 기준으로 회전 복제 |
| `reverse_list` | 리스트 역순 |
| `sort_list` | 숫자 오름차순과 원래 인덱스 출력, 동일 값의 순서 유지 |
| `shift_list` | 양수는 왼쪽 이동, wrap 또는 잘라내기 |
| `cull_pattern` | 반복 패턴에서 true인 항목 제거 |
| `dispatch` | 반복 패턴의 true/false 항목을 A/B로 분리 |
| `merge` | 두 리스트를 순서대로 연결 |
| `bounds` | 숫자 리스트의 최솟값·최댓값 |
| `random` | 범위·개수·seed로 재현 가능한 숫자 생성 |

예시: `Random` → `Sort List` → `List Item`으로 정렬된 값을 선택하거나,
`Series` → `Unit Z` → `Move`로 층별 형상을 배치할 수 있습니다.
`Bounds`의 두 출력을 기존 `Remap`의 원래 범위 입력에 연결하면 값을 새 범위로 변환합니다.

Item 입력은 가장 긴 리스트 길이에 맞춰 실행하고, 짧은 리스트의 마지막 값을 반복합니다.
List 입력은 리스트 전체를 받습니다. 중첩 리스트가 생길 수 있지만 Grasshopper의
경로 기반 Data Tree·Graft·Flatten 전체 동작을 구현한 것은 아닙니다.

## 경량화와 형상 범위

- Rust/egui와 OpenGL을 사용합니다. Electron·내장 브라우저·Rhino SDK를 번들에 넣지 않습니다.
- 화면 이동이나 노드 배치만 바뀌면 이미 계산한 출력과 메시를 재사용합니다.
- 기본 프레임버퍼의 멀티샘플링은 0으로 설정해 GPU 메모리 사용을 줄이고
  소프트웨어·원격 그래픽 환경의 실행 호환성을 높였습니다.
- 실행 취소는 전체 편집 기록의 반복 복사 대신 기록 위치를 저장하고,
  재실행에는 취소한 연산 묶음만 보관합니다.
- 배열은 한 번의 컴포넌트 실행당 최대 4,096개, 추정 형상 데이터 64 MiB로 제한합니다.
  이는 앱 전체 메모리 상한이 아니며 여러 입력 형상이나 GPU 버퍼는 추가 메모리를 사용합니다.
- seed 난수는 외부 난수 라이브러리 없이 동일 입력에서 동일 값을 재생성합니다.

곡선은 해석적 곡선과 NURBS를 사용하고, 표면·입체 연산의 출력은 테셀레이션 메시입니다.
Loft는 단면 사이를 연결한 메시이며 Rhino의 모든 로프트 옵션과 같지 않습니다.
Sweep1은 단면의 방향을 레일을 따라 운반해 메시를 만듭니다. 닫힌 레일과 단면의
이음매는 정점 인덱스로 연결되며, 열린 레일의 양 끝은 열려 있습니다.
돌출은 닫힌 평면 프로파일의 끝을 막고, 파이프는 열린 경로의 양 끝을 막습니다.
면적·체적은 메시 근사값이며 체적은 닫힌 메시에서 해석해야 합니다.

`.3dm`·`.gh`·`.ghx` 파일 호환, 메시 Boolean·Trim/Split과
선택형 OpenCascade B-rep Boolean·Trim·Fillet은 [호환·고급 연산 안내](INTEROP.md)를
참고하세요. Rhino 플러그인과 전체 Grasshopper Data Tree는 지원하지 않습니다.

## 참고한 공식 문서

명령의 목적과 입력 흐름은 McNeel의
[Circle](https://docs.mcneel.com/rhino/8/help/en-us/commands/circle.htm),
[Arc](https://docs.mcneel.com/rhino/8/help/en-us/commands/arc.htm),
[Ellipse](https://docs.mcneel.com/rhino/8mac/help/en-us/commands/ellipse.htm),
[Polygon](https://docs.mcneel.com/rhino/8mac/help/en-us/commands/polygon.htm),
[ExtrudeCrv](https://docs.mcneel.com/rhino/8/help/en-us/commands/extrudecrv.htm),
[Loft](https://docs.mcneel.com/rhino/8/help/en-us/commands/loft.htm),
[EdgeSrf](https://docs.mcneel.com/rhino/8/help/en-us/commands/edgesrf.htm),
[Sweep1](https://docs.mcneel.com/rhino/8/help/en-us/commands/sweep1.htm),
[Sweep2](https://docs.mcneel.com/rhino/8/help/en-us/commands/sweep2.htm),
[Fillet](https://docs.mcneel.com/rhino/8/help/en-us/commands/fillet.htm),
[Chamfer](https://docs.mcneel.com/rhino/8/help/en-us/commands/chamfer.htm),
[Extend](https://docs.mcneel.com/rhino/8/help/en-us/commands/extend.htm),
[Cap](https://docs.mcneel.com/rhino/8/help/en-us/commands/cap.htm),
[OffsetMesh](https://docs.mcneel.com/rhino/8/help/en-us/commands/offsetmesh.htm),
[Rebuild](https://docs.mcneel.com/rhino/8/help/en-us/commands/rebuild.htm),
[Area](https://docs.mcneel.com/rhino/8/help/en-us/commands/area.htm),
[AreaCentroid](https://docs.mcneel.com/rhino/8/help/en-us/commands/areacentroid.htm),
[Rotate3D](https://docs.mcneel.com/rhino/8/help/en-us/commands/rotate3d.htm),
[Mirror](https://docs.mcneel.com/rhino/8/help/en-us/commands/mirror.htm),
[Contour·Section](https://docs.mcneel.com/rhino/8/help/en-us/commands/contour.htm),
[Make2D](https://docs.mcneel.com/rhino/8/help/en-us/commands/make2d.htm),
[DupBorder](https://docs.mcneel.com/rhino/8/help/en-us/commands/dupborder.htm),
[ExtractWireframe](https://docs.mcneel.com/rhino/8/help/en-us/commands/extractwireframe.htm),
[ProjectToCPlane](https://docs.mcneel.com/rhino/8mac/help/en-us/commands/projecttocplane.htm),
[CPlane](https://docs.mcneel.com/rhino/8/help/en-us/commands/cplane.htm),
[Project](https://docs.mcneel.com/rhino/8mac/help/en-us/commands/project.htm),
[Pull](https://docs.mcneel.com/rhino/8/help/en-us/commands/pull.htm),
[Scale](https://docs.mcneel.com/rhino/8/help/en-us/commands/scale.htm),
[Distance](https://docs.mcneel.com/rhino/8/help/en-us/commands/distance.htm),
[Angle](https://docs.mcneel.com/rhino/8/help/en-us/commands/angle.htm),
[Radius](https://docs.mcneel.com/rhino/8/help/en-us/commands/radius.htm),
[Orient](https://docs.mcneel.com/rhino/8/help/en-us/commands/orient.htm),
[Orient3Pt](https://docs.mcneel.com/rhino/8mac/help/en-us/commands/orient3pt.htm),
[Array](https://docs.mcneel.com/rhino/8/help/en-us/commands/array.htm),
[Join](https://docs.mcneel.com/rhino/8/help/en-us/commands/joincopy.htm),
[Explode](https://docs.mcneel.com/rhino/8/help/en-us/commands/explode.htm),
[Split](https://docs.mcneel.com/rhino/8/help/en-us/commands/split.htm)을 참고했습니다.
리스트 처리 방식은
[Grasshopper 데이터 구조 가이드](https://developer.rhino3d.com/guides/grasshopper/gh-algorithms-and-data-structures/data-structures/)
및 [Data Trees 설명](https://developer.rhino3d.com/en/guides/grasshopper/the-why-and-how-of-data-trees/)을
참고했으며 위 표에 MantisCAD의 실제 지원 범위를 구분했습니다.
