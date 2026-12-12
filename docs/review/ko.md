# 두 설계안 비교하기

[English](README.md) · [Rhino 플러그인 안내](../RHINO_REVIEW.md) · [예제 파일](../../examples/review/)

**Rhino 없이도 바로 볼 수 있습니다.** 스타터 ZIP을 풀고 `MantisCAD-Review.html`을 여세요. 아래쪽 링크로 조명과 파사드를 전환할 수 있습니다. 두 예제 모두 오프라인에서 동작합니다.

**펜던트 조명부터 열어 보세요.** Rhino에서 `MantisCADReview`를 실행하고 **조명 · 240 → 320**을 선택한 뒤 **화면 맞춤**을 누르세요. **A만**, **B만**, **A + B 겹치기**를 차례로 선택하면 아랫부분은 그대로 있고 윗부분이 80 mm 높아진 모습을 볼 수 있습니다. 정면 뷰에서 **입면 · 6 → 9**를 선택하면 위치가 바뀐 격자선이 보입니다. **끄기**를 선택하면 미리보기가 사라집니다.

[조명](https://domeido.asuscomm.com/mantis/#review/lamp)과 [파사드](https://domeido.asuscomm.com/mantis/#review/facade) 웹 데모를 브라우저에서 열어 보세요. 다른 예제를 보려면 [lamp.mantis](../../examples/review/lamp.mantis)나 [facade.mantis](../../examples/review/facade.mantis)를 끌어 놓으세요. 파일은 기기에서 열립니다. **나란히**, **겹쳐 보기**로 비교하고 **PNG 저장**으로 비교 이미지를 받을 수 있습니다.

## Rhino에서 조명 높이 기록하기

1. 패널의 **예제 파일**에서 [lamp.3dm](../../examples/review/lamp.3dm)을 여세요. 메시 24개를 모두 선택하고 `MantisCADReview`를 실행한 뒤 **선택 저장…**을 누릅니다. 처음 사용할 때는 표시할 이름을 입력해 이 기기에서 서명 키를 만듭니다.
2. **새 검토 파일**로 표시되는지 확인합니다. 변수 이름에 `Height (mm)`, 값에 `240`을 입력하고 설명을 적습니다. **서명 후 저장…**을 눌러 개인 작업 폴더에 `my-lamp.mantis`로 저장하세요.
3. [lamp-320.3dm](../../examples/review/lamp-320.3dm)을 여세요. 새 문서에서 `MantisCADReview`를 실행하고 **검토 열기…**로 `my-lamp.mantis`를 다시 불러옵니다. 메시 24개를 모두 선택하고 **선택 저장… → 리비전 추가**를 선택합니다. 같은 변수 이름에 값은 `320`을 넣고 변경 내용을 적어 저장하세요.
4. A를 #1, B를 #2로 지정하고 **비교 → 화면 맞춤**을 누릅니다. 측정한 세 치수 중 마지막 값이 각각 240 mm와 320 mm인지 확인하세요. 두 파일에서 같은 부품은 같은 객체 ID를 사용합니다.

## Grasshopper에서 폭 18 m 파사드의 분할 수 바꾸기

1. Rhino에서 단위가 **밀리미터**인 빈 문서를 만들고 Grasshopper에서 [facade.gh](../../examples/review/facade.gh)를 여세요. 기본 컴포넌트로 만든 예제입니다. [facade.3dm](../../examples/review/facade.3dm)은 6칸 설계를 따로 확인할 수 있는 참고 파일입니다.
2. **MantisCAD → Review → MantisCAD Capture**를 추가합니다. **Floor lines**를 **G**에 연결한 뒤 **Shift**를 누른 채 **Bay lines**도 **G**에 연결하세요. `Bays`라고 적은 텍스트 패널을 **N**에, **Bays** 슬라이더를 **V**에 연결합니다.
3. 값이 **6**일 때 **C** 출력이 12인지 확인합니다. Capture를 우클릭하고 **MantisCAD에서 캡처…**를 선택해 새 검토 파일에 설명을 적고 서명합니다.
4. **Bays**를 **9**로 바꾸면 **C**가 15로 바뀝니다. 다시 캡처하고 **리비전 추가**를 선택합니다. 객체 수가 달라졌다는 안내가 나오면 15개인지 확인하고 진행하세요. 전체 폭은 18,000 mm로 유지되고 칸 너비는 3,000 mm에서 2,000 mm로 줄어듭니다. 전체 선 길이는 174,000 mm에서 210,000 mm로 늘어납니다.

## 검토 파일 공유와 후속 편집

**사본 내보내기…**에는 이전 형상, 설명, 표시 이름과 공개 키도 들어갑니다. 공유 전에 전체 이력을 확인하세요. **초대 문구 복사**를 사용한 뒤 `.mantis` 사본은 직접 첨부하고 `.mantis-key`는 개인 보관하세요. 예제 서명 키는 공개된 데모용 키입니다. 작성자 확인이 필요하면 신뢰할 수 있는 경로로 받은 공개 키와 대조하세요.

검토 파일은 캡처한 형상과 값을 담습니다. 원본 설계는 Rhino나 Grasshopper에서 수정하세요. 파라메트릭 설계를 해보려면 Rhino 패널의 **웹 뷰어**를 열고 **MantisCAD 열기**를 선택하세요. 본편의 **File → Open workspace / chain…**에서 [tower.mantis](../../examples/review/tower.mantis)를 여세요. **Design parameters**에서 **levels**를 12에서 18로 바꾸고 뷰포트 위에서 **F**를 누르세요.
