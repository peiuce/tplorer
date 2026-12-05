# tplorer

[English](README.md) | **한국어**

**XYplorer**와 **OneCommander**에서 영감을 받아 **Rust + Win32 + Direct2D/DirectWrite**로 제작한 초고속 네이티브 Windows 파일 탐색기입니다.

Electron이나 WebView2 없이 약 2.7 MB 단일 포터블 실행 파일로 동작하며, 하드웨어 가속 UI와 Everything급 내장 초고속 전역 인덱서를 제공합니다.

---

## 주요 기능

### 성능 및 아키텍처
- **네이티브 Win32 + Direct2D / DirectWrite**: 60fps 하드웨어 가속 렌더링, Per-Monitor DPI v2, DWM 다크 타이틀바 지원.
- **초고속 디렉토리 스캔**: `FindFirstFileExW(FindExInfoBasic, FIND_FIRST_EX_LARGE_FETCH)`, `\\?\` 긴 경로 지원, Rayon 병렬 자연 정렬, `ReadDirectoryChangesW` 실시간 변경 감지.
- **내장 Everything급 초고속 전역 인덱서** (외부 프로그램 불필요):
  - 관리자 권한 실행 시 **NTFS MFT (`FSCTL_ENUM_USN_DATA`)** 직접 열거, 일반 권한에서는 **Rayon 병렬 `FindFirstFileExW`** 백그라운드 인덱싱 자동 전환.
  - 디스크 캐시(`data\instant_index.bin`)로 실행 직후 0ms 대기 없이 즉시 검색 가능.
  - 공백 AND 검색(`rust main`), 확장자(`ext:pdf` / `*.rs`), 폴더/파일 전용(`folder:` / `file:`), 경로(`path:`), 제외(`!node_modules`) 문법 지원.
- **오프라인 네트워크 드라이브 방어**: 접속 불가한 NAS/UNC 공유 폴더 접근 시 2.5초 비동기 타임아웃으로 UI 멈춤 방지.
- **완전 포터블**: 모든 설정과 캐시가 `<실행폴더>\data\`에 저장됩니다(`Startup.ini`로 경로 변경 가능).

### 파일 관리 및 탐색
- **듀얼 패널 & 다중 탭**: 좌우/상하 분할, 탭 잠금/고정, 휠 클릭 탭 닫기, `Ctrl+Shift+T` 닫은 탭 복구, 비활성 패널 위 마우스 휠 스크롤, 마우스 뒤로/앞으로 버튼(`XBUTTON1`/`XBUTTON2`).
- **계층형 폴더 트리**: 로컬 드라이브 하위 폴더 지연 로딩(`▸`/`▾`), 즐겨찾기(Quick Access), 네트워크(매핑 드라이브 + UNC 직접 추가/삭제), 최근 방문(Recent), 가상 컬렉션(Paper Folder).
- **네이티브 주소창 & 인라인 이름 변경**:
  - 클릭 가능한 Breadcrumb 경로 표시 + `Alt+D` / `Ctrl+L` / 빈 공간 클릭 시 네이티브 Win32 `EDIT` 편집창 전환(커서·선택·한글 IME 완벽 지원).
  - `F2` 네이티브 이름 변경: 파일은 확장자 제외 이름만 자동 선택(`F2` 재입력 시 전체 선택 토글), 긴 파일명 자동 가로 스크롤.
- **드래그 앤 드롭 (내부 + 외부 앱 연동)**: 단일/멀티 항목을 하위 폴더·반대편 패널·탭·Breadcrumb·좌측 트리·Paper Folder로 이동/복사(`Ctrl` 복사 / `Shift` 이동), 창 밖으로 끌면 네이티브 **OLE `DoDragDrop`**으로 바탕화면·외부 앱에 드롭 가능.
- **전용 백그라운드 복사/이동 엔진**: 2 MB 버퍼 큐(일시정지/재개) + 파일 충돌 시 **스마트 덮어쓰기 다이얼로그**(`Overwrite` / `Keep Both` / `Skip` / `Cancel` + `Apply to all`).
- **다단계 실행 취소 / 다시 실행**: `Ctrl+Z` / `Ctrl+Y`.

### 프리뷰 및 파워 툴
- **텍스트 선택·복사 가능한 프리뷰 패널 & Spacebar 확장 프리뷰**:
  - 이미지(WIC GPU), **PDF 1페이지**(Windows 내장 `Windows.Data.Pdf`), 동영상·Office·SVG 썸네일(`IShellItemImageFactory`), Markdown/HTML(`W` 키로 웹 뷰 열기), 소스 코드/텍스트, 바이너리 Hex 덤프.
  - 프리뷰 텍스트, 메타데이터, SHA-256 / MD5 해시값을 마우스로 드래그 선택해 `Ctrl+C`로 바로 복사 가능.
- **일괄 이름 변경 실시간 미리보기 (`Ctrl+M`)**: 토큰(`<name>`, `<num:3>`, `<ext>`) 및 정규식 찾기/바꾸기 실시간 `변경 전 → 변경 후` 미리보기.
- **ZIP 가상 폴더 열람 & 압축/해제**: Central Directory 즉시 열람 + 우클릭 `Extract ZIP Here` / `Compress to ZIP`.
- **0ms 커스텀 우클릭 메뉴**: 지연 없는 전용 우클릭 메뉴(`F9` 설정에서 커스텀 `.exe` 앱 추가/삭제 가능), `Shift` 또는 `Ctrl` + 우클릭 시 Windows 전체 쉘 메뉴(`IContextMenu`) 표시.
- **기타**: OneCommander 스타일 Age 배지 컬럼, 폴더 용량 계산 및 인라인 바, 중복 파일 찾기(크기 → 4KB → SHA-256), 본문 검색(`memchr` + `rayon`), 색상 라벨(`Ctrl+1..6`), 커맨드 팔레트(`Ctrl+K`).

---

## 주요 단축키

| 단축키 | 기능 |
| :--- | :--- |
| `Alt+D` / `Ctrl+L` | 주소창 편집 (전체 선택 상태로 진입) |
| `Ctrl+T` / `Ctrl+W` / `Ctrl+Shift+T` | 새 탭 / 탭 닫기 / 닫은 탭 복구 |
| `Ctrl+F` / `Ctrl+Shift+F` | 현재 폴더 실시간 필터 / 내장 초고속 전역 검색 |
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
