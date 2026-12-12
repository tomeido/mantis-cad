# MantisCAD

**Parametric CAD for humans and AI agents.** Edit a 3D model in the browser or on your desktop,
then use the CLI to review which parameters changed, who signed the edit, and how the geometry changed.

사람과 AI 에이전트가 같은 설계를 편집할 수 있는 오픈소스 파라메트릭 CAD입니다.
서명된 이력을 따라 설계 변수와 3D 형상이 어떻게 달라졌는지 확인하세요.

**[웹에서 시작 · Open in browser](https://domeido.asuscomm.com/mantis/)** ·
[설치판 · Desktop previews](https://github.com/tomeido/mantis-cad/releases) ·
[English quick start](#english-quick-start) ·
[Agent protocol](AGENT_PROTOCOL.md) ·
[MIT License](LICENSE)

**[Rhino 8 + Grasshopper · Review beta](https://tomeido.github.io/mantis-cad/)** · [설치 안내](docs/RHINO_REVIEW.md) · [Windows ZIP · 다운로드](https://github.com/tomeido/mantis-cad/releases/download/rhino-v0.1.0-beta.1/MantisCAD-Review-0.1.0-beta.1-windows.zip) · [조명 비교](https://tomeido.github.io/mantis-cad/review.html#review/lamp) · [Try the facade](https://tomeido.github.io/mantis-cad/review.html#review/facade) · [A/B 화면 보기](docs/review/preview.png)

선택한 형상이나 슬라이더 결과를 저장하고 A/B를 겹쳐 보세요. 서명된 `.mantis` 파일 하나로 공유할 수 있습니다.
Compare two options in Rhino or review a local file in your browser. [Pendant & facade walkthrough](docs/review/README.md) · [한국어 예제](docs/review/ko.md)

![Twisted tower at the same scale. Revision 2 by bob has 12 levels and 704 triangles. Revision 3 by demo-agent has 18 levels and 1,088 triangles.](docs/agent-history.png)

## 12층에서 18층으로 · Agent demo

[트위스트 타워 예제](examples/demo-chain.json)에서 모의 에이전트가 `levels` 슬라이더를 찾아
**12에서 18로** 바꿉니다. 원본은 그대로 두고, 새 작업 파일에 서명한 변경 한 건을 기록합니다.
위 그림은 두 리비전에서 내보낸 메시를 같은 축척으로 렌더링한 결과입니다.
Rust와 C 컴파일러가 있으면 저장소 루트에서 아래 명령으로 재현할 수 있습니다. AI 서비스나 API 키는 필요 없습니다.

Run this from a checkout of `main` with [Rust](rust-toolchain.toml) and a C toolchain.
A scripted agent changes one slider in a temporary workspace, checks the dry run against the
signed commit, and compares both meshes. It uses the real CLI with no AI service or API key.

```bash
cargo test --locked -p mantis-cli --test agent_history -- --nocapture
```

```text
Simulated agent changed levels from 12 to 18. The original workspace is unchanged.
Revision 2 (bob) -> 3 (demo-agent) | dry run matched | signature verified
Preview mesh | 384 -> 576 vertices | 704 -> 1088 triangles | geometry_changed
```

**직접 편집하기** · 소스에서 빌드한 앱의 빈 화면이나 **File** 메뉴에서 **Open tower example**을 선택하세요.
타워는 별도 작업공간에 열립니다. [웹 앱](https://domeido.asuscomm.com/mantis/)이나 설치판에 이 버튼이 없다면
[예제 파일](examples/demo-chain.json)을 내려받아 **File → Open workspace / chain…**으로 여세요.
**Model → Design parameters**에서 `levels`를 18로 바꾸고 3D 화면에 마우스를 놓고 **F**를 누르면 전체가 보입니다.

[작은 화면](docs/tower-mobile.png)에서는 **Design**에서 값을 바꾸고 **Fit**으로 모델을 화면에 맞추세요.
**Graph**에서 노드 연결을 확인하고 **History**에서 변경을 커밋할 수 있습니다.
**Project**에서 원래 작업공간으로 돌아갑니다.

외부 에이전트를 연결할 때는 [데모 코드](crates/mantis-cli/tests/agent_history.rs)와
[JSON 편집 절차](AGENT_PROTOCOL.md)를 참고하세요.

## 설계 이력을 저장하는 방식

슬라이더 추가, 원 그리기, 로프트 연결 같은 편집을 `GraphOp`로 기록합니다.
커밋하면 작성자가 연산 묶음에 서명합니다. 다른 사용자는 새 블록만 받아 검증하고
같은 연산을 재생해 모델을 다시 만듭니다.

동봉된 12층 타워의 JSON 파일은 9,384바이트이며, 연산 38개로 정점 384개와 삼각형 704개를
재생성합니다. 외부 CAD에서 가져온 형상과 B-rep 연산 결과는 원본이나 미리보기 데이터도
노드 파라미터에 보관하므로 프로젝트 크기가 그만큼 늘어납니다.

평가 순서·직렬화·해시 경로에서는 `BTreeMap`과 `Vec`으로 순서를 고정합니다.
라이브러리가 난수와 시계에 의존하지 않도록 UI에서 노드 ID를 생성해 연산에 기록합니다.
블록 해시는 오직 연산+메타데이터만 커버하므로 플랫폼 간 부동소수점 미차가 체인을 포크시킬
수 없습니다. 가져온 CAD 형상은 저장된 원본과 미리보기가 기록의 일부이며,
외부 엔진을 다시 실행하지 않고 그 데이터를 재생합니다.

## 아키텍처

- **mantis-kernel** — 순수 기하: `Vec3/Mat4/Plane`, 해석적 곡선(선/폴리라인/원/호) +
  유리 NURBS(de Boor, 주기적 닫힘 지원), 워터타이트 프리미티브(박스/구/실린더/콘/토러스),
  extrude(귀자르기 캡)/revolve/loft/pipe(평행이동 프레임)/planar surface,
  닫힌 메시 Boolean·평면 Trim/Split, OBJ 내보내기.
- **mantis-graph** — `Component` 트레이트 + 레지스트리, 결정론적 위상정렬 평가기
  (더티 추적 캐시), Grasshopper의 longest-list 매칭, 빌트인 컴포넌트
  (Params/Maths/Sets/Vector/Curve/Surface/Transform/Analysis).
- **mantis-chain** — `Block { index, prev_hash, timestamp, author, author_pk, message, ops, hash, sig }`.
  `hash = sha256(정규 JSON)`, `sig = ed25519(해시 원바이트)`. 검증은 해시 링크·서명·
  **전체 op 리플레이 가능성**까지 확인. fast-forward 병합(`try_extend`), 타임트래블 리플레이,
  공개 원장에 앵커링 가능한 검증 완료 head 체크포인트(`audit`).
- **mantis-history** — 서명 체인의 두 블록 리비전을 리플레이해 노드·연결·
  파라미터의 순변화와 구간 커밋을 비교. 현재 평가기로 preview 형상을 다시 계산해
  점·곡선·메시 fingerprint, 경계, 면적, 체적과 변경 분류를 생성하며 파생 형상은
  별도 스냅샷으로 중복 기록하지 않음.
- **mantis-protocol** — 프로젝트 manifest, scoped genesis, 서명된 접근권한 원장, 동기화 DTO,
  portable workspace를 앱·서버·관리 CLI·AI agent가 공유하는 버전 고정 계약.
- **mantis-app** — eframe/egui. glow 3D 뷰포트(궤도/팬/줌, z-up), 직접 구현한 노드 에디터
  (와이어 드래그, 검색 팔레트, 인라인 슬라이더, 커밋 전 Undo/Redo), 체인 패널
  (커밋/푸시/풀/타임트래블).
  네이티브와 브라우저(wasm) 동일 코드베이스.
- **mantis-server** — `tiny_http` 단일 바이너리: 공개 읽기·초대키 쓰기의 다중 프로젝트
  `/api/v2`, CAS 방식 Push, 서명된 ACL 원장, 요청 제한, 내구성 있는 원자적 저장,
  health/readiness, OpenAPI 3.1과 wasm 앱 정적 서빙. 기존 `/api/*` 단일 체인 모드도 유지.
- **mantis-admin** — 운영자/owner가 프로젝트 생성, writer 초대·회수, export·검증·복원,
  legacy 단일 체인 마이그레이션을 수행하는 CLI. 비밀키는 서버에 보관하지 않음.
- **mantis-cli** — 헤드리스: 키 생성, 컴포넌트 카탈로그, GraphOp 배치의 dry-run·평가·서명,
  그래프 JSON 관측, 리비전 `diff`, 감사 체크포인트, 리플레이→OBJ 내보내기.

## 협업 모델 (git과 닮음)

1. 편집하면 op가 **pending 목록**에 쌓이며 로컬 그래프에 즉시 적용됩니다.
2. **Commit** — pending ops를 ed25519 서명된 블록으로 봉인.
3. **Push** — 서버 head 위에 fast-forward로 얹음. 다른 사람이 먼저 푸시했다면:
4. **Pull** — 새 블록 검증·리플레이 후 내 pending ops를 재적용합니다. 충돌 op는 삭제하지 않고
   recovery 목록에 보존합니다.
5. 블록 슬라이더로 **과거 어느 시점의 모델이든 재생**할 수 있습니다.

개인 워크스페이스는 브라우저 IndexedDB 또는 네이티브 앱 데이터 디렉터리에 자동 저장됩니다.
자동 저장은 로컬 WIP만 보존하며 Commit/Push/Pull을 대신 실행하지 않습니다.
브라우저의 live signing identity는 브라우저/OS 프로필 보호에 의존하므로 공유 PC에서는 전용
프로필을 사용하고, 앱에서 암호화된 `.mantis-key` 백업을 별도로 보관하세요.

## 사용 방법

### 건축 파사드를 만들어 Grasshopper로 전달하기

1. **Design → Model → Facade grid…**를 엽니다. 기본 기준선은 XY 평면의 (0, 0)에서 (18000, 0)까지이며 단위는 mm입니다. 좌표를 입력하거나 **Pick two points in viewport**로 기존 곡선의 바닥 끝점에 맞출 수 있습니다.
2. 4층, 층고 3000 mm, 6베이의 미리보기를 확인하고 **Create grid**를 누릅니다. **Design → Model**에서 `Bays`를 9로 바꾸면 폭 18 m를 유지하면서 간격이 3000 mm에서 2000 mm로 바뀝니다. **Nodes**에서 선을 만드는 정의를 직접 편집할 수 있습니다. **F**는 전체 형상을 화면에 맞춥니다.
3. Windows 등 데스크톱 앱에서 **File → Export GHX…**로 현재 보고 있는 정의를 새 파일에 씁니다. 지원 범위 밖의 노드가 있으면 노드 편집기에서 해당 위치를 확인합니다. 동료는 Rhino의 문서 단위를 mm로 설정하고 Grasshopper에서 GHX를 열어 같은 슬라이더를 조정합니다. 돌아온 GHX는 빈 작업공간에서 **CAD… → Import → Choose file…**로 선택한 뒤 **Import file**을 누릅니다. 작업 중인 프로젝트와 이력은 **Ctrl/⌘+S**로 `.mantis`에 저장합니다.

### 서명한 설계 버전 납품과 검증

데스크톱의 **File → Version proof…**에서 납품할 커밋 번호를 고르고 **Export GHX and receipt…**를 누릅니다. 첫 커밋은 같은 창의 **Commit these edits**로 만들 수 있습니다. 선택한 리비전으로 GHX를 생성하고 블록과 실제 파일의 SHA-256을 `.ghx.receipt.json`에 기록합니다. 이후의 미커밋 편집은 작업공간에 남습니다.

공개 시간 증명이 필요할 때만 **Delivery files → Request timestamp**를 사용합니다. 이 동작에는 PATH에서 실행할 수 있는 선택형 `ots`가 필요합니다. 예를 들어 별도 Python 환경에 `pip install opentimestamps-client`로 설치할 수 있습니다. 요청 직후에는 확인 대기 상태이며, 나중에 **Refresh proof**로 같은 영수증의 `.ots`를 갱신합니다. 캘린더에는 해시가 전달됩니다. 독립적인 Bitcoin 검증에는 동기화된 Bitcoin Core 노드에 대한 클라이언트 접근이 필요합니다. [OpenTimestamps 클라이언트](https://github.com/opentimestamps/opentimestamps-client)

GHX·영수증·시간 증명을 같은 폴더에 원래 파일명으로 전달합니다. 수신자는 **Delivery files → Choose delivered GHX… → Verify delivery**에서 파일과 시간 증명을 확인합니다. **Add .mantis history…**로 서명 이력도 제공하면 해당 커밋에서 GHX를 재생성해 정확한 바이트까지 대조합니다. GHX를 수정해 다시 저장하면 새 납품 파일로 취급합니다. Windows 성능 목표와 Rhino 8 왕복 절차는 [출시 검사](docs/PERFORMANCE.md)에 있습니다.

### 프로젝트 열기·저장과 3D 선택

**File → Open workspace / chain…** 또는 **Ctrl/⌘+O**로 프로젝트를 열고,
**Save .mantis as… / Ctrl/⌘+S**로 저장합니다. 브라우저에서는 파일 업로드·다운로드,
설치형 앱에서는 파일 선택창을 사용하며 `.mantis` 파일을 화면에 끌어 놓아도 열립니다.
미커밋 작업과 복구 목록도 함께 보관하고 서명 비밀키는 포함하지 않습니다.

3D 뷰포트에서 점·곡선·메시를 클릭하면 해당 출력 노드가 선택됩니다.
**Shift+클릭**으로 선택을 추가·해제한 뒤 명령창에서 이동·회전·돌출을 이어갈 수
있습니다. 빈 공간 클릭은 선택을 해제하고 드래그는 기존처럼 카메라를 회전합니다.

### 비주얼 스크립트에서 여러 노드 선택하기

빈 공간을 **마우스 왼쪽 버튼으로 드래그**하면 선택 사각형에 걸친 노드를 함께 선택합니다.
**Shift+드래그**는 기존 선택에 추가하고, **Shift+클릭**은 개별 노드의 선택을 켜고 끕니다.
선택한 노드 하나를 드래그하면 함께 이동하며, **Delete**로 함께 삭제할 수 있습니다.
화면 이동은 **마우스 가운데 버튼 드래그** 또는 빈 공간에서 **Space+왼쪽 드래그**, 확대·축소는
휠 스크롤입니다. 박스 선택 중 **Esc**를 누르면 이전 선택으로 돌아갑니다.
웹버전과 윈도우 설치판에서 같은 방식으로 동작합니다.

### 설계 구조와 곡선 품질 확인하기

**Design → Model**에서 모델의 연결 관계와 주요 치수를 한곳에서 확인하고 수정합니다.
3D 뷰포트의 **Zebra**로 표면 미리보기를 검사하고, 명령창에서 `CurvatureComb 32 1`,
`CurveContinuity 0.001 0.5 0.001`, `BlendCurve 1`로 곡률 빗살·끝점 연속성·접선 블렌드를
사용합니다. 기존 Undo/Redo와 서명 이력에 연결되며 별도 CAD 설치가 필요하지 않습니다.
정확한 지원 범위와 예제는 [설계·형상 품질 도구](docs/DESIGN_QUALITY.md)를 참고하세요.

### 파일 호환과 B-rep 연산

**CAD…**에서 `.3dm`·`.ghx`·`.gh`·STEP을 가져오고 저장합니다.
**Solids & fillets**에서 OpenCascade B-rep 생성·Boolean·평면 Trim·모서리 Fillet을
사용합니다. GHX와 메시 연산은 기본 앱에서, 3DM·STEP·B-rep·바이너리 GH는
선택형 호환팩에서 처리합니다. [지원 범위와 사용법](docs/INTEROP.md)을 확인하세요.

### 명령으로 모델링하기

**Commands… / Ctrl+K (macOS: ⌘K)** 에서 `Circle 5`, `Box 10 20 30`처럼
명령을 실행합니다. 생성된 노드가 선택된 상태에서 `ExtrudeCrv 10`, `Move 10 0 0`,
`ArrayLinear 5 10 0 0`을 이어서 실행하면 편집 가능한 슬라이더와 연결이 자동으로
만들어집니다. 여러 곡선을 `Join`으로 연결한 뒤 닫힌 결과를 돌출하거나,
`Explode`로 구성 곡선을 각각 편집할 수 있습니다. 곡선 교차는 `Intersect`로 확인하고, `Split`과 `Trim`으로 그 위치에서 자를 수 있습니다. 명령 하나는 실행 취소 한 단계로 처리됩니다.

입력값·출력값 검사창에서 노드를 수정할 수 있습니다.
[명령 및 기능 가이드](docs/COMMANDS.md)에 예제와 지원 범위를 정리했습니다.
직선·원형 배열, 리스트 정렬·이동·분기·병합, seed 난수가 추가되었고,
화면 이동 중 재평가와 실행 취소 기록의 중복 복사를 줄였습니다.

설치 파일 제작·실행 방법은 [설치 가이드](docs/INSTALL.md)를 참고하세요.
앱은 네이티브 Rust/egui 프로그램으로, 설치 후 서버 없이 로컬 작업을 할 수 있습니다.

공개 웹 앱은 [domeido.asuscomm.com/mantis/](https://domeido.asuscomm.com/mantis/)에서 바로
실행할 수 있습니다. 동일한 OCI 이미지를 직접 호스팅하면 하나의 HTTPS 주소에서 브라우저 UI와
협업 API를 함께 사용할 수 있습니다. 브라우저의 개인 워크스페이스는 로컬에 자동 저장되고,
원격 변경은 명시적으로 Commit/Pull/Push합니다.

### GitHub Release

플랫폼별 설치 파일, 호환팩과 `SHA256SUMS`는 [GitHub Releases](https://github.com/tomeido/mantis-cad/releases)에서
받을 수 있습니다. 설치와 체크섬 검증 방법은 [설치 가이드](docs/INSTALL.md)에 안내되어 있습니다.

### Docker로 로컬 웹 실행

첫 green `main` 빌드가 GHCR 이미지를 공개한 뒤에는 저장소를 복제하지 않고도 같은 웹 앱과
서버를 로컬에서 실행할 수 있습니다:

```bash
docker volume create mantis-data
docker run --detach --name mantis-cad \
  --init \
  --publish 127.0.0.1:7878:7878 \
  --read-only --tmpfs /tmp:rw,noexec,nosuid,size=64m \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --mount source=mantis-data,target=/data \
  ghcr.io/tomeido/mantis-cad:latest
# → http://127.0.0.1:7878
```

원격 프로젝트 생성까지 하려면 위 컨테이너에 운영자 **공개키**만
`--env MANTIS_OPERATOR_KEYS=<64-hex-public-key>`로 전달하세요. 비밀키는 컨테이너에 넣지
않습니다. 아직 첫 이미지가 발행되지 않았다면 아래 Compose 빌드나 소스 실행 방식을 사용합니다.

저장소 checkout이 있는 경우 Compose로 동일한 보안 옵션과 설정 파일을 적용할 수 있습니다:

```bash
cp compose.env.example .env
docker compose up --detach
# → http://127.0.0.1:7878

# GitHub 이미지 대신 현재 checkout을 빌드
docker compose -f compose.yaml -f compose.build.yaml up --build
```

서버 데이터는 `mantis-cad_mantis-data` 볼륨에 남습니다. 프로젝트 생성·멤버 초대·백업과
자체 호스팅 설정은 [배포 및 운영 가이드](docs/DEPLOYMENT.md)를 참고하세요.

### 신뢰 가능한 백업 검증·복원

`mantis-admin`의 export 안에 든 값만 다시 신뢰 기준으로 사용하면, 내부적으로는 유효한 과거 포크를
최신 정본으로 오인할 수 있습니다. operator 공개키와 chain/access head는 반드시 별도의 서명된
백업 기록이나 배포 기록에서 가져오세요. `--operator-pk`에는 신뢰하는 키를 쉼표로 여러 개 전달할
수 있습니다.

```bash
# 권장 검증: 두 head가 모두 있어야 “canonical, externally anchored”로 판정
mantis-admin project verify \
  --file example-project.export.json \
  --operator-pk "<trusted-operator-pk-1>,<trusted-operator-pk-2>" \
  --expected-project example-project \
  --expected-genesis "<out-of-band-genesis-hash>" \
  --expected-head "<out-of-band-chain-head>" \
  --expected-access-head "<out-of-band-access-head>"

# 복원: operator 신뢰 기준과 두 head는 필수
mantis-admin project import \
  --server "https://<replacement-service.example>/mantis" \
  --file example-project.export.json \
  --operator-pk "<trusted-operator-pk-1>,<trusted-operator-pk-2>" \
  --expected-project example-project \
  --expected-genesis "<out-of-band-genesis-hash>" \
  --expected-head "<out-of-band-chain-head>" \
  --expected-access-head "<out-of-band-access-head>"
```

`project verify`는 `--operator-pk`가 필수입니다. 두 expected head 중 하나라도 빠지면 무결성과
operator 신뢰만 확인하고 외부 앵커가 없는 상태라는 경고를 냅니다. `--expected-project`와
`--expected-genesis`는 선택 사항이지만 복원 대상을 더 엄격히 고정하므로 함께 쓰는 것을 권장합니다.

### 소스에서 실행

```bash
# 네이티브 GUI
cargo run --locked --release -p mantis-app

# 브라우저 번들 + 다중 프로젝트 서버
cargo install --locked --version 0.21.14 trunk
(cd crates/mantis-app && \
  trunk build index.html --release --locked --dist ../../dist --public-url /)
MANTIS_DATA_DIR=./mantis-data MANTIS_DIST_DIR=./dist \
  cargo run --locked --release -p mantis-server
# → http://127.0.0.1:7878

# 기존 단일 체인 호환 모드
cargo run --locked --release -p mantis-server -- \
  --port 7878 --chain mantis-chain.json

# 헤드리스 데모: 트위스트 타워 체인 생성 → 검증 → OBJ로 리플레이
cargo run --locked -p mantis-cli -- demo --out demo-chain.json
cargo run --locked -p mantis-cli -- verify demo-chain.json
cargo run --locked -p mantis-cli -- replay demo-chain.json --obj tower.obj

# 서명된 리비전 1→2의 정의·형상 변경 비교
cargo run --locked -p mantis-cli -- diff examples/demo-chain.json --from 1 --to 2
cargo run --locked -p mantis-cli -- diff examples/demo-chain.json --from 1 --to 2 --json \
  > history-diff.json
```

### 정의·형상 변경 이력 비교

GUI에서 저장한 `.mantis` 작업 파일과 CLI의 체인 JSON을 모두 읽습니다.
파일을 검증한 뒤 커밋된 리비전끼리 비교합니다. 미커밋 편집과 복구 목록은
비교에서 제외되며 파일에 그대로 남습니다.

```bash
# 저장한 작업 파일의 마지막 두 리비전 비교
cargo run --locked -p mantis-cli -- diff model.mantis
```

`diff FILE [--from N] [--to N] [--geometry-scope preview|all] [--json]`의 `N`은
genesis를 0으로 하는 블록 인덱스입니다.
`--to`를 생략하면 head, `--from`까지 생략하면 head 직전(가능하지 않으면
genesis)과 비교합니다. 일반 출력은 `(from, to]` 구간의 커밋·연산 수, 노드·연결의
순변화, 선택 범위의 점·곡선·메시 개수와 면적·부호 체적, 객체 변경 수를 요약합니다.
`--json`은 동일한 보고서와 구간의 원본 `GraphOp`를 schema version 1 JSON으로 출력합니다.

보고서의 `engine_version`과 `evaluator_provenance`는 비교에 사용한 현재 평가기를
설명합니다. `registry_contract_hash`는 컴포넌트 이름과 순서 있는 입출력 포트의
이름·종류·접근 방식·기본값을 SHA-256으로 요약하며, `build_id`는 빌드 시
`MANTIS_GIT_SHA` 값입니다(미지정·빈 값은 `unknown`). 사람용 출력에도 둘 다 표시합니다.
계약 해시는 평가 함수·커널 구현이나 노드 파라미터 의미까지 식별하지 않으며,
과거 커밋의 실행 환경 복원을 보장하지 않습니다. 이 필드가 없는 이전 보고서의
provenance는 미상으로 유지합니다. 자세한 범위는 [MVP_SCOPE](docs/MVP_SCOPE.md)를 참고하세요.

형상 비교의 기본 범위는 `preview`로, 미리보기가 켜진 노드의 점·곡선·메시를 비교합니다.
`--geometry-scope all`은 `__preview=false`인 숨긴 노드의 형상과 중간 출력까지 포함합니다.
두 범위 모두 스칼라·텍스트·평면은 형상 객체로 세지 않으며, 같은 형상이 여러 노드에서
출력되면 각각 집계하므로 `all`의 면적·체적 합계는 최종 솔리드의 합집합 측정값이 아닙니다.
사람용 출력의 `geometry scope`와 JSON의 `geometry.scope`에 선택한 범위를 표시합니다.
이 필드가 없는 기존 version 1 보고서는 `preview`로 해석합니다. 숨긴 노드의 형상 평가
실패도 `all`에서는 완전성 진단에 포함됩니다. 서명된 체인과 동기화 형식은 바꾸지 않습니다.

`diff` 입력 파일은 공백을 포함해 최대 **32 MiB (33,554,432바이트)**까지 허용합니다.
한도보다 1바이트까지만 더 읽어 크기 초과를 확인하고, 초과하면 JSON 파싱·체인 검증·평가 전에
한도를 명시한 오류와 종료 코드 1을 반환하며 보고서를 출력하지 않습니다.
이 제한은 CLI `diff`에만 적용됩니다. `mantis-history` 직접 호출, 노드 수,
형상 평가 비용과 출력 보고서 크기에 대한 별도 예산은 아직 없습니다.

분류는 `no_effect`, `layout_only`, `definition_only`, `geometry_changed`, `incomplete`입니다.
`incomplete`는 fingerprint 변화는 없지만 평가 오류·너무 깊은 리스트·비유한 형상
때문에 “형상이 변하지 않았다”를 보장할 수 없음을 뜻합니다. 형상은 체인에 남은
스냅샷이 아니라 **현재 바이너리의 평가기**로 다시 계산한 선택 범위의 출력입니다.
메시 fingerprint는 테셀레이션의 정확 비교이지
공차를 고려한 B-rep 동치성 판정이 아니며, `.gh`, `.ghx`, `.3dm` 파일을 직접 읽지 않습니다.
상세한 가정·위험·비범위는 [MVP 범위](docs/MVP_SCOPE.md)에 정리했습니다.

## AI agent 편집 프로토콜

에이전트 전용 우회 API를 만들지 않고 GUI와 동일한 `GraphOp`를 사용합니다. 따라서 사람이 만든
모델을 에이전트가 이어서 편집하거나, 에이전트의 결과를 사람이 노드 그래프에서 그대로 확인할 수
있습니다.

```bash
cargo run -p mantis-cli -- init model.mantis.json
cargo run -p mantis-cli -- keygen --name agent-1 --out agent.identity.json
cargo run -p mantis-cli -- catalog --json > catalog.json
cargo run -p mantis-cli -- graph model.mantis.json --json > graph.json

# edit.ops.json을 만든 뒤, 쓰지 않고 전체 검증
cargo run -p mantis-cli -- apply model.mantis.json --ops edit.ops.json \
  --identity agent.identity.json --message "primary mass" --dry-run

# 동일 배치를 원자적으로 서명·커밋
cargo run -p mantis-cli -- apply model.mantis.json --ops edit.ops.json \
  --identity agent.identity.json --message "primary mass"
cargo run -p mantis-cli -- audit model.mantis.json
```

`apply`는 포트 범위·타입, 파라미터 이름·타입, 그래프 구조와 최종 평가까지 통과한 경우에만 한
블록으로 봉인합니다. 검증 실패는 기존 파일을 바꾸지 않으며, 저장 중 프로세스가 중단되어도
원자적 교체 덕분에 이전 체인 또는 완성된 새 체인 중 하나만 남고 부분 JSON은 노출되지 않습니다.
전체 JSON 계약과 예제는 [AGENT_PROTOCOL.md](AGENT_PROTOCOL.md)에 있습니다.

GUI와 CLI는 컴포넌트의 같은 파라미터 정의를 사용하므로 명령창의 이름 붙은 슬라이더,
가져온 CAD 형상과 Grasshopper 저장 리스트도 에이전트가 이어서 편집할 수 있습니다.
`--expected-head`와 문서 잠금으로 오래된 계획·동시 저장을 처리하며,
`--json-errors`로 실패 원인을 자동화 도구가 읽을 수 있습니다.
원격 프로젝트는 `mantis-cli pull FILE --server URL --project ID`로 받아 편집하고,
`push`로 서명된 변경을 게시합니다. 큰 텍스트 파라미터는 기본 조회에서 요약되며
`graph --json --node ID --full-parameters`로 필요한 노드만 전체 조회합니다.

빌드 도구 버전은 `rust-toolchain.toml`과 워크플로에 고정되어 있습니다. Pull request에서는 native
테스트·clippy·wasm 빌드·컨테이너 smoke test를 모두 실행합니다.

## 체인 포맷 (동결)

```jsonc
{
  "index": 1,
  "prev_hash": "9f2c…",            // sha256 링크
  "timestamp_ms": 1751871234567,
  "author": "alice",
  "author_pk": "3b7a…",            // ed25519 공개키 (hex)
  "message": "tower profile",
  "ops": [                          // ← 체인에 실리는 유일한 데이터
    {"op":"AddNode","id":"…32hex…","type_name":"circle","pos":[120.0,80.0]},
    {"op":"Connect","from":["…",0],"to":["…",0]},
    {"op":"SetParam","id":"…","key":"value","value":{"Number":3.5}}
  ],
  "hash": "…",                      // sha256(위 필드들의 정규 JSON)
  "sig": "…"                        // ed25519(hash 원바이트)
}
```

## 상태

- ✅ kernel · graph · chain · protocol · app · server · admin · cli 워크스페이스 검증
  (정확한 최신 테스트 수와 빌드 결과는 CI가 기준)
- ✅ wasm 및 네이티브 동시 컴파일
- ✅ e2e 협업 검증: 푸시 / 멱등 재푸시 / 포크 409 거부 / 변조 무시 /
  검증 오류 422 / 저장 전 실패 500 롤백 / 저장 후 불확실 500 fail-stop /
  페이지 pull / 감사 체크포인트 /
  경로탐색 400 / 바이트 단위 결정론적 리플레이
- ✅ 에이전트 편집 검증: 카탈로그 발견 / 현재 그래프 관측 / dry-run / 잘못된 포트·파라미터
  거부 / 평가 / Ed25519 서명 / 원자적 파일 교체 / provenance audit
- ✅ 인간 편집 검증: 동작 단위 Undo/Redo / 다중 선택 이동·삭제 그룹화 / 커밋 불변 경계
- ✅ 적대적 멀티렌즈 리뷰 통과 — 확정 결함 수정 완료:
  - **체인 무결성**: 비유한(NaN/±Inf) op이 해시를 충돌시키고 체인을 재로드
    불능으로 만들던 결함 차단 (`ChainError::NonFinite`)
  - **타입 강제변환**: 점→평면 배선이 거부되던 문제 수정
  - **지오메트리 견고성**: 비유한 방향/축이 NaN 메시를 만들던 경로 차단

---

### English quick start

Open the [web app](https://domeido.asuscomm.com/mantis/) or install a
[desktop preview](https://github.com/tomeido/mantis-cad/releases). In a source build,
choose **Open tower example** on the empty canvas or in **File** to open a separate workspace.
If your version lacks this button, download [demo-chain.json](examples/demo-chain.json)
and choose **File → Open workspace / chain…**. Set `levels` to 18 in
**Model → Design parameters**. Hover over the 3D view and press **F** to fit the tower.

On a [small screen](docs/tower-mobile.png), use **Design** to edit the sliders and **Fit** to frame the model.
Use **Graph** to inspect the connections, **History** to commit the edit and **Project**
to switch workspaces. Save a local `.mantis` workspace to compare the revisions.

From a source checkout, run `cargo run --locked -p mantis-cli -- diff model.mantis`.
The CLI validates the workspace and compares committed revisions. It leaves unsigned
edits and recovery operations untouched. The input limit for `diff` is 32 MiB.

For automation, follow the [agent protocol](AGENT_PROTOCOL.md). The GUI and CLI share a
node graph and a signed history of edits. Imported CAD nodes also retain their geometry or
source data. You can run MantisCAD locally or [host your own server](docs/DEPLOYMENT.md).
