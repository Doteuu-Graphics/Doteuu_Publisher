# 도트 퍼블리셔 (Dot Publisher)

서버 관리자가 **"우리 서버에는 이 모드·플러그인·설정, 플레이어에게는 이 모드·설정"** 을 한 번만 정하면,
서버용·플레이어용 배포 파일을 만들어 **GitHub에 자동으로 올려 주는** 프로그램이에요.
플레이어는 [도트 런처](https://github.com/Doteuu-Graphics/Doteuu_Launcher)에 주소 한 줄만 넣으면 되고, 서버는 [도트 서버 엔진](https://github.com/Doteuu-Graphics/Doteuu_ServerEngine)이 같은 주소로 맞춰져요.

> **소스 코드를 고칠 필요가 없어요.** 공식 설치 파일을 받아 그대로 쓰면 돼요.
> 서버 구성, 모드, 번역, 공지, 런처 꾸미기, 올릴 저장소까지 모두 프로그램 화면에서 정해요.

> 현재 상태: **개발 중 · 첫 정식 릴리스 준비 중** (Windows).

## 이런 걸 할 수 있어요
- **프로젝트 = 런처 하나의 서버 목록.** 프로젝트 안에 서버를 여러 개 넣으면 런처에 그 서버들이 순서대로 보여요.
- **Modrinth에서 찾아 넣기**: 모드·플러그인·리소스팩·쉐이더를 넣으면 **클라이언트·서버 중 어디에 들어갈지** 자동으로 정하고, 대상마다 맞는 파일을 골라요(클라이언트는 Fabric 모드, Paper 서버는 플러그인, 프록시는 Velocity 플러그인). 필요한 의존 모드도 함께 넣어요.
- **모드린스 그대로 찾기**: 모드린스 웹사이트처럼 종류·카테고리·로더·환경 필터, 관련도·다운로드·최신 정렬, 페이지 넘김, 소개·갤러리·버전별 변경 내역을 보고 원하는 판을 골라 넣어요.
- **의존성·호환성 검사**: 필요한 모드가 빠졌는지, 게임 버전·로더가 맞는지, 함께 쓰면 안 되는 모드가 있는지 알아서 찾아 알려 주고 버튼 하나로 고쳐요.
- **업데이트 확인**: 넣어 둔 모드·플러그인의 새 판을 찾아 "v1 → v2"로 보여 주고, 하나씩 또는 모두 업데이트해요.
- **한글화**: 모드·플러그인의 언어 파일을 열어 번역하고, 한국어 팩·직접 수정·별도 파일 중 하나로 내보내요.
- **직접 만든 파일**: `options.txt`, 설정 폴더 등을 함께 보내요(늘 맞춤 / 처음 한 번만).
- **공지**: 서버마다 런처에 보일 공지를 쓰고 고치고 지워요. 저장하면 **바로 GitHub에 올라가** 런처에 반영돼요.
- **런처 꾸미기**: 서버 아이콘, 홈 배경 슬라이드. GIF·움직이는 WebP도 되고, MP4·WebM 영상은 움직이는 WebP로 바꿔 넣어요(FFmpeg 사용).
- **게시 미리 보기와 기록**: 게시하기 전에 서버마다 무엇이 추가·버전 변경·제거되는지 보여 주고, 지난 게시 기록도 남겨요.
- **GitHub에 게시**: 저장소를 고르거나 새로 만들어, 배포 파일을 올리고 GitHub Pages 주소를 만들어 줘요. 다시 설치해도 저장소에서 프로젝트를 되살릴 수 있어요.

---

## 1. 설치하기
1. [Releases](https://github.com/Doteuu-Graphics/Doteuu_Publisher/releases)에서 받아요. (첫 정식 릴리스 전에는 비어 있을 수 있어요.)
   - `DotPublisher_<버전>_x64-setup.exe` — 설치형(보통은 이것)
   - `DotPublisher_<버전>_x64_portable.zip` — 설치 없이(데이터는 폴더 안 `data\`)
2. 설치 파일을 실행해요. "Windows의 PC 보호" 창이 뜨면 **추가 정보 → 실행**(코드 서명 준비 중).
3. **도트 퍼블리셔**를 실행하면 대시보드가 보여요.

## 2. 처음부터 게시까지 (Step by Step)

### 2-1. GitHub 계정 연결 (한 번만)
배포 파일을 올릴 곳이에요. GitHub 계정이 없으면 <https://github.com>에서 먼저 만들어요.

1. GitHub에서 **Settings → Developer settings → Personal access tokens → Fine-grained tokens → Generate new token**.
2. 권한을 골라요. 둘 중 하나:
   - **퍼블리셔가 저장소를 만들게 하기(쉬움)**: Repository access **All repositories**, Permissions **Administration · Contents · Pages** 를 **Read and write**.
   - **권한을 좁게**: GitHub에서 공개 저장소를 직접 하나 만들고, Repository access는 그 저장소만, Permissions **Contents · Pages** 를 Read and write.
3. 만든 토큰(`github_pat_…`)을 복사해요. **토큰은 비밀번호와 같아요. 다른 사람에게 보여 주지 마세요.**
4. 퍼블리셔 오른쪽 위 **계정 → 토큰으로 연결**에 붙여 넣고 **연결**. 토큰은 이 PC의 Windows 자격 증명 관리자에만 저장돼요.

### 2-2. 프로젝트 만들기
1. 왼쪽 **프로젝트 → 새 프로젝트**.
2. 이름(예: `우리 서버`)을 넣으면 식별자가 자동으로 채워져요 → **만들고 서버 추가**.

### 2-3. 서버 추가하기
1. 이름, 마인크래프트 버전(예: `26.3`), 모드 로더(Fabric이면 최신 안정 버전이 자동으로 채워져요).
2. **접속 주소**: 플레이어가 접속할 주소. 집 IP 대신 **도메인**(예: `play.example.com`)을 권해요 — 배포 파일은 공개돼서 누구나 볼 수 있거든요.
3. 베드락 친구도 들어오게 하려면 **베드락 크로스플레이**를 켜요(서버 엔진 네트워크라면 베드락 포트는 자바 포트 + 1).
4. **구성**: `네트워크`(Velocity 프록시 + Paper 서버 여럿) 또는 `서버 하나`.
   - 네트워크의 Paper 서버 식별자(예: `lobby`·`life`·`wild`)는 **서버 엔진에서 만든 네트워크의 서버 이름과 같게** 해 두면 연결이 쉬워요.
5. **만들기**. 프로젝트에 서버를 더 넣으려면 왼쪽 **서버 추가**를 반복해요.

### 2-4. 모드·플러그인 넣기
1. 서버 화면 **모드·플러그인** 탭 → **Modrinth에서 찾아 넣기**.
2. 위쪽에서 종류(모드·플러그인·리소스팩·쉐이더)를 고르고 검색해요. 왼쪽 필터(카테고리·로더·환경)와 정렬은 모드린스 사이트와 같아요. 기본으로 이 서버의 게임 버전·로더에 맞는 것만 보여요.
3. **넣기**를 누르면 가장 잘 맞는 판이 들어가요. 카드를 누르면 소개·갤러리·버전 목록이 열리고, **이 판 넣기**로 원하는 판을 골라 넣을 수도 있어요.
   - 필요한 모드(예: Iris → Sodium)는 함께 들어가요. 함께 쓰면 좋은 모드는 "함께 넣기"로 제안하고, 함께 쓸 수 없는 모드가 있으면 넣기 전에 물어봐요.
4. **← 들어 있는 것**으로 돌아오면 위쪽 **검사**에 문제가 보여요(필요한 모드가 빠짐, 게임 버전이 맞지 않음 등). **넣기 / 맞는 판으로 / 빼기**를 누르면 고쳐져요.
5. **업데이트 확인**을 누르면 새 판이 있는 항목이 "v1 → v2"로 보여요. **업데이트** 또는 **모두 업데이트**.
6. 넣은 항목을 누르면 대상별(클라이언트·프록시·로비…) 파일과 버전이 보여요. 버전을 직접 바꾸거나, 필요 없는 곳은 **×**로 빼요.
7. "주의" 배지가 있으면 눌러 읽어 보세요(예: 정식 버전이 없어 베타를 골랐어요).

**Modrinth에 없는 모드·플러그인(직접 받은 jar)**
1. 같은 탭의 **내 파일 넣기**를 누르고 jar를 고르거나, jar 파일을 탭 위로 끌어다 놓아요(여러 개 한꺼번에 돼요).
2. 퍼블리셔가 jar 안의 정보(`fabric.mod.json`, `quilt.mod.json`, `mods.toml`, `plugin.yml`, `paper-plugin.yml`, `velocity-plugin.json`)로 이름·판·종류를 읽고 놓을 곳을 정해요.
   - 클라이언트 모드 → 클라이언트 `mods/` (클라이언트 로더가 돌릴 수 있을 때만. Fabric 모드는 Quilt에서도 돼요)
   - Paper·Purpur 플러그인 → 그런 서버마다 `plugins/`, Velocity 플러그인 → 프록시 `plugins/`, 서버용 Fabric 모드 → Fabric 서버 `mods/`
   - 맞는 곳이 없으면(예: Fabric 프로젝트에 Forge 모드) 이유를 알려 주고 넣지 않아요.
3. 목록에 **내 파일** 표시와 판이 함께 보여요. 클라이언트에서는 필수·선택 묶음을 고를 수 있어요.
4. **새 판으로 바꾸려면** 새 jar를 똑같이 넣으면 돼요. 같은 모드(같은 id)면 새 항목을 만들지 않고 그 항목을 바꾸고, 런처에는 "v1 → v2"로 보여요.
5. 이렇게 넣은 파일은 의존성 검사·업데이트 확인에서 빠지고, 게시할 때 **내 저장소에 그대로 올라가요**. 그 모드의 라이선스가 재배포를 허락하는지 확인하세요.
- jar가 아닌 파일(설정 폴더, `options.txt` 등)은 **파일** 탭에서 넣어요.

### 2-5. (선택) 한글화 · 파일 · 공지 · 꾸미기
- **한글화** 탭: 왼쪽에서 모드를 고르고 → 언어 파일을 열어 번역 → **저장**.
- **파일** 탭: 서버 폴더의 `files`에 넣어 둔 파일을 골라 **넣기**(처음 한 번만 / 늘 맞춤). 폴더 위치는 **다시 읽기** 버튼에 마우스를 올리면 보여요.
- **공지** 탭: **새 공지** → 제목·썸네일·본문(마크다운) → **등록하고 올리기**.
- **설정** 탭 → **런처 꾸미기**: 서버 아이콘, 배경 슬라이드(이미지 파일 또는 `https://` 이미지 링크). **파일 고르기**로 PNG·JPEG·WebP·GIF나 MP4·WebM·MOV 영상을 넣을 수 있어요. 영상은 10초까지 움직이는 WebP(배경 1280px, 아이콘 256px, 8MB 이하)로 바뀌어요. 바꾸려면 FFmpeg가 필요해요. 없으면 화면에서 **FFmpeg 받기**로 받을 수 있어요(Windows).

### 2-6. 올릴 곳 정하고 게시하기
1. 프로젝트 화면 **설정 → 올릴 곳**에서 **GitHub 저장소**를 고르거나, **새 저장소 → 만들어 쓰기**.
2. **게시** 탭 → **검사** → **게시하면 바뀌는 것**(서버마다 추가·버전 변경·제거)을 확인하고 → **게시**. 호환성 검사에 문제가 남아 있으면 "그래도 게시"를 체크해야 게시돼요.
3. 끝나면 **런처에 넣을 주소**가 나와요. 예: `https://<계정>.github.io/<저장소>/distribution.json` → **복사**.
   - "GitHub Pages가 꺼져 있어요"가 보이면 저장소 **Settings → Pages**에서 `main` / `(root)`를 켜요.
4. 이 주소를 **플레이어**(도트 런처)와 **서버 PC**(도트 서버 엔진 배포 연결)에 알려 주면 끝이에요.

> **게시 기록**에서 지난 게시마다 무엇이 바뀌었는지 볼 수 있어요. **예전 파일 → 정리하기**는 현재와 직전 2번 게시가 쓰지 않는 오래된 파일을 저장소에서 지워요(누를 때만).

> 모드를 바꾸면 다시 **게시**만 누르면 돼요. 플레이어 런처는 다음 실행 때, 서버는 엔진에서 "새 배포 확인 → 적용"으로 맞춰져요. 공지는 게시를 누르지 않아도 저장할 때 바로 올라가요.

## 3. 도트 제품군은 어떻게 함께 동작하나요?

```mermaid
flowchart LR
  P["도트 퍼블리셔<br/>(여기)"] -->|"게시"| G[("GitHub 저장소 + Pages<br/>distribution.json · 명세 · 공지")]
  G -->|"배포 연결<br/>(서버용 명세)"| E["도트 서버 엔진<br/>서버에 플러그인·설정 적용"]
  G -->|"서버 목록 주소<br/>(플레이어용 명세·공지)"| L["도트 런처<br/>모드·설정 맞추고 접속"]
  E --> S(("마인크래프트 서버"))
  L --> S
```

1. **퍼블리셔**가 서버마다 *서버용 명세*(플러그인·설정)와 *플레이어용 명세*(모드·설정), 그리고 서버 목록 `distribution.json`을 만들어 GitHub에 올려요. Modrinth 파일은 복사하지 않고 원본 주소와 해시만 적어요.
2. **서버 엔진**은 배포 주소에서 자기 서버의 서버용 명세를 찾아, 파일 크기·해시를 확인하고 서버 폴더에 넣어요.
3. **런처**는 같은 주소에서 서버 목록·공지·플레이어용 명세를 읽어, 플레이어 PC를 서버와 같은 환경으로 맞춘 뒤 접속시켜요.
4. 파일 형식은 [Doteuu Core](https://github.com/Doteuu-Graphics/Doteuu_Core)에 공개돼 있어서, 퍼블리셔 없이 직접 만들어도 되고 다른 도구와 섞어 써도 돼요.

## 4. 데이터는 어디에 저장되나요?
- 설치형: `%APPDATA%\Doteuu\Dot Publisher\data` · 포터블: 폴더 안 `data\`
- 게시할 때마다 프로젝트 파일·번역·공지가 저장소의 `.publisher/` 폴더에도 보관돼요(비밀값 없음). 다른 PC나 다시 설치한 뒤에는 **계정 → 배포 저장소 → 프로젝트 → 가져오기**로 되살려요.

---

## 5. 프로그램 업데이트

화면 오른쪽 위 설정 아이콘 옆에 **지금 버전**(예: `v0.1.1`)이 보여요.

- **새 버전이 나오면** 버전 표시 둘레가 강조되고 점이 깜빡여요. 마우스를 올리면 "새 버전이 나왔어요: v0.2.0"이라고 알려 줘요.
- **버전을 누르면** 업데이트 창이 열려요. **지금 확인**으로 바로 확인하고, 새 버전이 있으면 릴리스 노트를 읽은 뒤 **받고 설치**를 누르면 돼요.
  1. 새 버전 파일을 받아요(진행률 표시).
  2. 받은 파일이 릴리스에 적힌 SHA-256과 같은지 확인해요. 다르면 설치하지 않아요.
  3. 퍼블리셔이 꺼지고, 설치형은 설치 파일이 조용히 설치되고, 포터블은 같은 폴더에 새 파일을 덮어써요 (`data\` 폴더는 그대로).
  4. 새 버전으로 다시 켜져요.
- **자동 확인**: 켜 두면 실행한 뒤 잠시 후 한 번, 그 뒤로 12시간마다 확인해요. 업데이트 창의 **업데이트 설정**에서 끌 수 있고, **시험판(pre-release)도 받기**를 고를 수 있어요.
- 개발용 빌드·macOS·Linux에서는 **릴리스 페이지 열기**로 직접 받아요.

## 개발자용: 소스에서 빌드하기

일반 사용에는 필요 없어요.

| 필요한 것 | 받는 곳 |
| --- | --- |
| Git | <https://git-scm.com> |
| Rust (stable) | <https://rustup.rs> |
| Visual Studio Build Tools — "C++를 사용한 데스크톱 개발" | <https://visualstudio.microsoft.com/visual-cpp-build-tools/> |
| Node.js 24 | <https://nodejs.org> |

```powershell
git clone https://github.com/Doteuu-Graphics/Doteuu_Publisher.git
cd Doteuu_Publisher
npm ci --prefix apps/web
npm ci --prefix apps/desktop
cd apps/desktop
npx tauri build          # → target/release/bundle/nsis/*-setup.exe
cd ../..
powershell -ExecutionPolicy Bypass -File scripts/package-portable.ps1   # → target/release/bundle/portable/
```

- 개발 실행: `cd apps/desktop && npx tauri dev` (`DP_DATA_DIR`로 임시 데이터 폴더를 지정하세요)
- 코어 테스트: `cargo test -p dp-core`
- "GitHub로 연결"(기기 코드 로그인)은 GitHub App 클라이언트 ID가 있는 빌드에서만 보여요(`.env`의 `DP_GITHUB_CLIENT_ID`, 커밋하지 않음). 없으면 토큰으로 연결해요.
- 기술: Rust · Tauri 2 · Svelte 5 + TypeScript
- 릴리스: `v*` 태그를 올리면 GitHub Actions(`.github/workflows/release.yml`)가 설치 파일과 포터블 zip을 만들어 초안 릴리스에 올려요.

### 업데이트를 받을 저장소 정하기 (포크·비공개 저장소)

프로그램은 **빌드할 때 정한 GitHub 저장소의 릴리스**에서 새 버전을 찾아요. 포크해서 내 이름으로 배포해도, 저장소를 비공개로 두어도 그 저장소의 새 릴리스를 감지하고 받아 설치할 수 있어요.

| 빌드 값 | 뜻 |
| --- | --- |
| `DP_UPDATE_REPO` | 업데이트를 볼 저장소 `owner/name`. 비우면 `Cargo.toml`의 `repository`(공식 빌드는 `Doteuu-Graphics/Doteuu_Publisher`) |
| `DP_UPDATE_TOKEN` | **비공개 저장소일 때만.** 그 저장소를 읽을 수 있는 토큰 |

**Step by Step — 포크한 저장소에서 자동 업데이트 받기**
1. 저장소를 포크하고 **Actions**를 켜요. 릴리스 워크플로(`.github/workflows/release.yml`)는 `DP_UPDATE_REPO`에 `github.repository`(바로 그 포크)를 넣어 빌드해요. 따로 설정할 것이 없어요.
2. 버전을 올릴 때는 `Cargo.toml`의 `version`을 올려 커밋하고, `v`+버전 태그(예: `v0.2.0`)로 릴리스를 만들어요. 워크플로가 설치 파일(`*_x64-setup.exe`)·포터블 zip(`*_x64_portable.zip`)·`SHA256SUMS.txt`를 그 릴리스에 올려요.
3. 초안(draft) 릴리스를 **Publish**하면, 이미 설치된 프로그램들이 자동 확인 때 그 버전을 찾아요. 초안·태그가 버전 모양이 아닌 릴리스는 무시해요.

**저장소가 비공개라면** GitHub API가 토큰 없이는 릴리스를 보여 주지 않아요. 둘 중 하나를 골라요.
- **A. 빌드에 읽기 토큰 넣기** — GitHub → Settings → Developer settings → **Fine-grained tokens** → Generate new token
  1. Repository access: **Only select repositories** → 그 저장소 하나
  2. Permissions → Repository permissions → **Contents: Read-only** (다른 권한은 주지 않아요)
  3. 만든 토큰을 저장소 **Settings → Secrets and variables → Actions → New repository secret**에 이름 `DP_UPDATE_TOKEN`으로 넣어요. 내 PC 빌드는 `.env`에 `DP_UPDATE_TOKEN=`으로.
  - ⚠️ 이 토큰은 프로그램 안에 들어가요. **프로그램을 가진 사람은 누구나 꺼낼 수 있고, 그 저장소의 소스와 릴리스를 읽을 수 있어요.** 믿는 사람에게만 나눠 줄 때 쓰고, 만료일을 정해 두고, 새는 것 같으면 바로 폐기하세요.
- **B. 사용자가 직접 토큰 넣기** — 업데이트 창 → **업데이트 설정 → 비공개 저장소 토큰**에 넣어요. OS 보호 저장소(Windows 자격 증명 관리자 등)에만 저장되고 화면에 다시 보이지 않아요. 저장소에 초대받은 사람만 쓸 수 있어요.
- (대안) 소스는 비공개로 두고 **릴리스만 올리는 공개 저장소**를 따로 만들어 `DP_UPDATE_REPO`를 그쪽으로 정하면 토큰이 필요 없어요.

받은 파일은 GitHub가 기록한 SHA-256(`digest`) 또는 `SHA256SUMS.txt`와 맞아야 설치돼요. 둘 다 없으면 설치하지 않아요. 확인·설치 규칙은 세 제품이 함께 쓰는 Core 크레이트 [`dot-update`](https://github.com/Doteuu-Graphics/Doteuu_Core/tree/main/crates/dot-update)에 있어요.

> GPL-3.0: 프로그램을 다른 사람에게 나눠 주면 받은 사람이 그 소스 코드를 얻을 수 있어야 해요. 저장소를 비공개로 두더라도 받은 사람이 요청하면 소스를 줄 수 있게 해 두세요.

## Code signing policy

Windows 릴리스는 [SignPath Foundation](https://signpath.org)의 무료 오픈소스 서명으로 서명해요(신청 중). 서명 범위·승인자·개인정보 처리: [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md)

## 라이선스

[GNU GPL v3.0 only](LICENSE)에 **7조 추가 조항**([NOTICE](NOTICE))을 더해 배포해요.

- 이 코드를 고치거나 바탕으로 만든 프로그램을 배포하면 그 프로그램도 GPL-3.0으로 소스를 공개해야 해요.
- **"Powered by Dot. Publisher & Dot. Core"** 문구를 프로그램의 정보 화면과 README에 그대로 남겨야 해요 (7조 b).
- 수정판은 다른 이름을 쓰고 Dot Publisher의 수정판임을 밝혀야 하며, 공식 Doteuu 배포처럼 보이게 하면 안 돼요 (7조 c).
- "dot.", "Dot Publisher", "Dot. Core", "Doteuu" 이름과 로고의 사용권은 주지 않아요 (7조 e).
- 공식 빌드의 GitHub App 클라이언트 ID는 소스에 없어요(`.env`의 `DP_GITHUB_CLIENT_ID`).

Powered by Dot. Publisher & Dot. Core

Designed and developed by Doteuu. Not an official Minecraft product. Not affiliated with Mojang or Microsoft.
