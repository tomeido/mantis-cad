# MantisCAD Review · 공개 베타

**공개 테스트 안내와 채널별 문안** · `MantisCAD-Review` v0.1.0-beta.1은 [GitHub 배포 페이지](https://github.com/tomeido/mantis-cad/releases/tag/rhino-v0.1.0-beta.1)에서 제공하는 베타입니다. Windows x64의 Rhino 8.21 이상(Rhino 8 계열)과 .NET 8을 대상으로 합니다. Grasshopper 예제는 Grasshopper 1용입니다. GitHub 공개 테스트와 Rhino 패키지 관리자 정식 등록은 별개입니다. 아래 문안은 채널별 게시 예시입니다.

[공개 소개 페이지](https://domeido.asuscomm.com/mantis/rhino.html) · [테스터 모집과 피드백](https://github.com/tomeido/mantis-cad/issues/357) · [GrasshopperDocs 등록 신청](https://github.com/grasshopper3d/GrasshopperDocsSite/issues/24)

## McNeel Forum · Pilot invitation

**Would you keep 6 bays or choose 9 on an 18 m facade?**

We’re testing MantisCAD Review for Rhino 8. Capture the two Grasshopper results and compare them in Rhino. Your reviewer can open the signed file in a browser and see which grid lines moved without running the definition. [Try the facade](https://domeido.asuscomm.com/mantis/#review/facade) · [Try the lamp](https://domeido.asuscomm.com/mantis/#review/lamp)

We’re looking for ten Windows x64 users on Rhino 8.21+ with .NET 8. Reply with your Rhino build to join the pilot. Can you install the preview, save two revisions and spot the change in five minutes? Tell us how long it took and where you got stuck. Please use the supplied examples and leave client files out of the thread. [Setup and examples](https://github.com/tomeido/mantis-cad/blob/main/docs/RHINO_REVIEW.md)

**폭 18 m 파사드, 6칸과 9칸 중 어느 쪽을 고르시겠어요?**

Grasshopper에서 두 안을 캡처하고 Rhino에서 겹쳐 보세요. 검토자는 서명된 파일을 브라우저로 열어 위치가 바뀐 격자선을 확인할 수 있습니다. [파사드 비교](https://domeido.asuscomm.com/mantis/#review/facade) · [조명 비교](https://domeido.asuscomm.com/mantis/#review/lamp)

Windows x64에서 Rhino 8.21 이상과 .NET 8을 쓰는 분 열 명을 모집합니다. 참여하려면 댓글로 Rhino 버전을 알려 주세요. 예제로 설치부터 두 안의 저장과 비교까지 5분 안에 되는지 확인하고, 걸린 시간과 막힌 단계를 알려 주세요. 고객 파일은 올리지 마세요. [설치와 예제](https://github.com/tomeido/mantis-cad/blob/main/docs/RHINO_REVIEW.md)

## food4Rhino · Package description

**MantisCAD Review** captures selected Rhino geometry or Grasshopper outputs alongside named values. Compare signed revisions in a viewport overlay and export a local `.mantis` file for browser review. Curves become polylines and surfaces become preview meshes. Keep the source model for editing. On Windows x64 with Rhino 8.21+ and .NET 8, install `MantisCAD-Review`, run `MantisCADReview` and start with the pendant. For Grasshopper 1, connect the final geometry to **MantisCAD Capture** and right-click to save.

**MantisCAD Review**로 Rhino 선택 형상이나 Grasshopper 출력과 변수 값을 기록하세요. 서명된 두 리비전을 뷰포트에서 겹쳐 보고 검토용 `.mantis` 파일을 내보낼 수 있습니다. 곡선은 폴리라인, 곡면은 미리보기 메시로 저장되므로 편집용 원본을 따로 보관하세요. Windows x64에서 Rhino 8.21 이상과 .NET 8을 사용하세요. `MantisCAD-Review` 설치 후 `MantisCADReview` 명령으로 조명 예제를 열어 보세요. Grasshopper 1에서는 최종 형상을 **MantisCAD Capture**에 연결하고 우클릭해 저장합니다.

## Community · Demo clip

**240 or 320 mm? Which pendant would you hang over your table?** [Compare the lamps](https://domeido.asuscomm.com/mantis/#review/lamp), switch to **Overlay** and save a PNG. To explore parametric editing, choose **Open MantisCAD** and change the [tower](https://github.com/tomeido/mantis-cad/raw/refs/heads/main/examples/review/tower.mantis) from 12 to 18 levels. What changed in the silhouette?

**240 mm와 320 mm, 식탁 위에 어떤 높이의 조명을 걸고 싶으세요?** [두 조명](https://domeido.asuscomm.com/mantis/#review/lamp)을 **겹쳐 보기**로 비교하고 PNG로 저장해 보세요. **MantisCAD 열기**로 본편에 들어가 [타워](https://github.com/tomeido/mantis-cad/raw/refs/heads/main/examples/review/tower.mantis)를 12층에서 18층으로 바꿔 보세요. 실루엣이 어떻게 달라졌나요?

## 공개 순서와 기준

- [ ] 깨끗한 Windows 환경의 Rhino 8.21과 출시 시점 최신 Rhino 8에서 동일한 패키지를 설치하고 재시작합니다. 예제 열기, 서명, 재열기, 업데이트, 제거, 사용자 파일 보존을 확인합니다.
- [ ] 조명 240→320 mm, 파사드 6→9칸을 Rhino와 브라우저에서 대조합니다. 정상 파일에는 서명 검증 완료가 표시되고, 서명 후 내용을 바꾼 파일은 열리지 않아야 합니다. 로컬 검토 파일이 전송되지 않는지, PNG가 두 안을 담는지 확인합니다.
- [ ] 공개 데모 링크 두 개, 설치 안내, 예제와 다운로드 체크섬을 확인합니다. McNeel Forum에서 10명을 모집하고 같은 패키지와 안내서를 제공합니다. **10명 중 8명 이상**이 도움 없이 설치부터 두 리비전 비교까지 **5분 이내**에 마치면 정식 출시를 진행합니다. 미달이면 막힌 단계부터 수정하고 다시 측정합니다.
- [ ] 검증한 정식 빌드를 Rhino 패키지 관리자와 GitHub에 공개하고 food4Rhino에 등록합니다. 커뮤니티에는 조명 비교 영상과 타워 편집 예제를 함께 소개합니다. 파일 손상이나 서명 검증 오류가 발견되면 배포를 중단하고 해당 버전과 대응 방법을 공지합니다.

| 공개일 기준 목표 | 30일 | 90일 | 집계 방법 |
|---|---:|---:|---|
| 패키지 다운로드 | 100 | 500 | GitHub Release의 플러그인 패키지 다운로드 합계 |
| 데모 방문 | 300 | 1,500 | 홍보 채널별 데모 전용 링크의 집계 방문 수 |
| GitHub 스타 | 20 | 100 | 저장소의 누적 스타 |
| 피드백 | 10 | 30 | 이슈와 커뮤니티에서 중복을 제거한 사용 후기·오류 보고 |
| 공개 예시 | 2 | 10 | 게시 허락을 받은 사용자 사례 |

매주 같은 요일에 누적치를 기록합니다. 다운로드는 설치자 수와 구분합니다. URL의 `#review` 부분은 서버 로그에 남지 않으므로 캠페인별 방문 수는 별도 유입 링크를 준비한 뒤 집계합니다. 모델·파일명·서명 키는 수집하지 않습니다.
