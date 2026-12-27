# tplorer

[English](README.md) | **한국어**

**XYplorer**와 **OneCommander**에서 영감을 받아 **Rust + Win32 + Direct2D/DirectWrite**로 제작한 초고속 네이티브 Windows 파일 탐색기입니다.

Electron이나 WebView2 없이 약 2.7 MB 단일 포터블 실행 파일로 동작하며, 하드웨어 가속 UI와 Everything급 내장 초고속 전역 인덱서를 제공합니다.

---

## 주요 기능

### 성능 및 아키텍처
- **네이티브 Win32 + Direct2D / DirectWrite (Fluent 2 UI)**: 60fps 하드웨어 가속 렌더링, 2단 슬림 헤더, Windows 11 네이티브 `Segoe Fluent Icons` 벡터 아이콘, Per-Monitor DPI v2, DWM 다크 타이틀바.
- **초고속 디렉토리 스캔**: `FindFirstFileExW(FindExInfoBasic, FIND_FIRST_EX_LARGE_FETCH)`, `\\?\` 긴 경로 지원, Rayon 병렬 자연 정렬, 디바운싱된 `ReadDirectoryChangesW` 실시간 변경 감지.
- **내장 Everything급 초고속 전역 인덱서** (외부 프로그램 불필요):
  - 관리자 권한 실행 시 **NTFS MFT (`FSCTL_ENUM_USN_DATA`)** 직접 열거, 일반 권한에서는 **Rayon 병렬 `FindFirstFileExW`** 백그라운드 인덱싱 자동 전환.
  - 디스크 캐시(`data\instant_index.bin`)로 실행 직후 0ms 대기 없이 즉시 검색 가능.
  - 공백 AND 검색(`rust main`), 드라이브+와일드카드(`d:*.pdf` / `ext:pdf`), 폴더/파일 전용(`folder:` / `file:`), 경로(`path:`), 제외(`!node_modules`) 문법 지원.
- **네트워크 드라이브 & OneDrive 무정지(Zero-Hang) 방어**: 디렉토리 스캔(2.5초), 네트워크 복사/이동/삭제(3초 사전 프로브 + Win32 `CancelSynchronousIo` 즉시 중단), 프리뷰 읽기(400ms), 비동기 MTA 아이콘 추출로 UI 멈춤 원천 차단.
- **완전 포터블**: 모든 설정과 캐시가 `<실행폴더>\data\`에 저장됩니다(`Startup.ini`로 경로 변경 가능).

### 파일 관리 및 탐색
- **My Computer (내 PC) 드라이브 대시보드**: 좌측 최상단 고정 항목에서 로컬/네트워크 드라이브의 유형, 전체/사용/여유 용량, 사용률 바, `Full %`, 클러스터 크기, 볼륨 시리얼, 파일 시스템을 비동기로 한눈에 표시.
- **폴더별 보기/정렬 자동 기억**: 특정 폴더에서 바꾼 정렬·보기 설정만 해당 경로에 기억되며(`Modified` 정렬 시 폴더/파일 통합 최신순 정렬), 미설정 폴더로 이동하면 기본 이름 정렬로 자동 복귀.
- **듀얼 패널 & 다중 탭**: 좌우/상하 분할, **듀얼패널 폴더 비교 (`F8`)**, 탭 우클릭 메뉴(복제/잠금/다른 탭 닫기), 탭 `×` 닫기 버튼, `Ctrl+Tab` 순환, `Ctrl+Shift+T` 닫은 탭 복구, `Alt+방향키` 및 마우스 측면 버튼.
- **`zoxide` 스타일 즉시 폴더 점프 (`Ctrl+J`)**: 즐겨찾기 + 최근 폴더 + 내장 전체 인덱스에서 실시간 퍼지 검색 후 즉시 이동.
- **계층형 폴더 트리**: `My Computer`, 로컬 드라이브(`▸`/`▾`), 네트워크(매핑 드라이브 + UNC 직접 추가/삭제), 즐겨찾기(Quick Access), 최근 방문(Recent), 가상 컬렉션(Paper Folder).
- **네이티브 주소창 & 인라인 이름 변경**:
  - 클릭 가능한 Breadcrumb 경로 표시 + `Alt+D` / `Ctrl+L` / 빈 공간 클릭 시 네이티브 Win32 `EDIT` 편집창 전환(커서·선택·한글 IME 완벽 지원).
  - `F2` 네이티브 이름 변경: 파일은 확장자 제외 이름만 자동 선택(`F2` 재입력 시 전체 선택 토글), 긴 파일명 자동 가로 스크롤.
- **드래그 앤 드롭 & 스마트 클립보드 붙여넣기**: 내부/외부 OLE `DoDragDrop` 완벽 지원 + 클립보드에 파일이 없을 때 `Ctrl+V`로 스크린샷(`.png`) 또는 텍스트(`.txt`)를 현재 폴더에 즉시 저장.
- **비동기 파일 작업 엔진 & 하이브리드 프로그레스 카드**: 복사·이동·휴지통/영구 삭제 전 과정 비동기 처리(로컬 2 MB / 네트워크 256 KB 적응형 버퍼), **스마트 덮어쓰기 충돌 다이얼로그**, 1초 이상 작업 시 우측하단 논-모달 플로팅 프로그레스 카드 자동 확장(일시정지/즉시 취소/ETA/대기열).
- **다단계 실행 취소 / 다시 실행**: `Ctrl+Z` / `Ctrl+Y`.

### 프리뷰 및 파워 툴
- **텍스트 선택·복사 가능한 프리뷰 패널 & Spacebar 확장 프리뷰**:
  - 이미지(WIC GPU), **PDF 1페이지**(비동기 `Windows.Data.Pdf`), 동영상·Office·SVG 썸네일(`IShellItemImageFactory`), Markdown/HTML(`W` 키로 웹 뷰 열기), 텍스트/코드(UTF-8, UTF-16 LE/BE, Windows CP949/ANSI 자동 디코딩), 바이너리 Hex 덤프.
  - 프리뷰 텍스트, 메타데이터, SHA-256 / MD5 해시값을 마우스로 드래그 선택해 `Ctrl+C`로 바로 복사 가능.
- **일괄 이름 변경 실시간 미리보기 (`Ctrl+M`)**: 토큰(`<name>`, `<num:3>`, `<ext>`) 및 정규식 찾기/바꾸기 실시간 `변경 전 → 변경 후` 미리보기.
- **ZIP 가상 폴더 열람 & 압축/해제**: Central Directory 즉시 열람 + 우클릭 `Extract ZIP Here` / `Compress to ZIP`.
- **0ms 커스텀 우클릭 메뉴**: 지연 없는 전용 우클릭 메뉴(`F9` 설정에서 커스텀 `.exe` 앱 추가/삭제 가능), `Shift` 또는 `Ctrl` + 우클릭 시 Windows 전체 쉘 메뉴(`IContextMenu`) 표시.
- **기타**: 반투명 알약 Age 배지 컬럼, 폴더 용량 계산 및 인라인 바, 중복 파일 찾기(크기 → 4KB → SHA-256), 본문 검색(`memchr` + `rayon`), 색상 라벨(`Ctrl+1..6`), 커맨드 팔레트(`Ctrl+K`).

---

## 주요 단축키

| 단축키 | 기능 |
| :--- | :--- |
| `Alt+D` / `Ctrl+L` | 주소창 편집 (전체 선택 상태로 진입) |
| `Alt+Left` / `Alt+Right` / `Alt+Up` | 뒤로 / 앞으로 / 상위 폴더 (드라이브 루트에서는 My Computer로 이동) |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | 다음 탭 / 이전 탭 순환 |
| `Ctrl+T` / `Ctrl+W` / `Ctrl+Shift+T` | 새 탭 / 탭 닫기 / 닫은 탭 복구 |
| `Ctrl+J` | 즉시 폴더 점프 (`zoxide` 스타일 퍼지 검색) |
| `Ctrl+F` / `Ctrl+Shift+F` | 현재 폴더 실시간 필터 / 내장 초고속 전역 검색 |
| `F8` | 듀얼패널 폴더 비교 |
| `Space` | 확장 프리뷰 (이미지, PDF, 텍스트/코드) |
| `F2` | 파일명 인라인 변경 (`F2` 재입력 시 이름↔전체 선택 토글) |
| `Ctrl+M` | 일괄 이름 변경 실시간 미리보기 모달 |
| `Ctrl+~` | 현재 폴더에서 터미널 열기 (`PowerShell` / `CMD`, `F9`에서 선택) |
| `Ctrl+K` | 커맨드 팔레트 |
| `Ctrl+1..6` / `Ctrl+0` | 색상 라벨 적용 / 해제 |
| `Ctrl+Shift+H` | SHA-256 & MD5 해시 계산 |
| `Ctrl+Shift+P` | 선택한 항목을 Paper Folder에 추가 |
| `F9` | 설정 (`General` / `Preview & Cols` / `Context Menu`) |
| `Shift` 또는 `Ctrl` + 우클릭 | Windows 기본 전체 우클릭 메뉴 |

---

## 소스에서 빌드하기

### 요구 사항
- Windows 10 / 11 (x64)
- Rust 툴체인 (`x86_64-pc-windows-msvc`, Rust 2024 edition / `rustc 1.85+`)

### 빌드 및 테스트
```powershell
cargo test
cargo build --release
```

빌드 완료 후 단일 포터블 실행 파일이 아래 경로에 생성됩니다:
```text
target\release\tplorer.exe
```

---

## 라이선스

MIT
