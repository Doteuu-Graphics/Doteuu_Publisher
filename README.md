# Dot Publisher

**dot.** 생태계의 배포 관리자 — 서버와 클라이언트의 실행 환경을 한 번 정의하고, 서버용·클라이언트용 배포 명세를 만들어 올린다.

- 상태: 개발 중 (P0: 프로젝트 만들기, Modrinth 모드·플러그인 자동 분류, 배포 폴더 게시)
- 생태계 원칙과 연동 계약: `Doteuu_Core/docs/ECOSYSTEM.md`

## 하는 일
- 런처 서버 목록에 보일 서버(단일 서버 또는 Velocity 프록시 + Paper 서버 여럿)를 만든다.
- Modrinth에서 모드·플러그인·리소스팩·쉐이더를 골라 넣으면, 버전 정보(로더·`environment`)로 **클라이언트·서버 중 어디에 들어갈지** 정하고 대상마다 맞는 파일을 고른다(예: 클라이언트는 Fabric 모드, Paper 서버는 플러그인, 프록시는 Velocity 플러그인).
- 설정 폴더·`options.txt` 같은 직접 만든 파일도 함께 보낸다.
- 게시하면 `distribution.json`, 클라이언트 명세, 서버마다 서버 명세가 든 배포 폴더를 만든다(형식: `Doteuu_Core`의 배포 명세 v1). 도트 런처와 도트 서버 엔진이 이 폴더를 읽는다.

## 개발
- 필요: Rust stable, Node.js 24
- `apps/web`, `apps/desktop`에서 각각 `npm install`
- 데스크톱 개발 실행: `cd apps/desktop && npx tauri dev`
- 코어 테스트: `cargo test -p dp-core`

## Code signing policy

Windows 릴리스는 [SignPath Foundation](https://signpath.org)의 무료 오픈소스 서명으로 서명한다(신청 중). 서명 범위·승인자·개인정보 처리: [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md)

## 라이선스

[GNU GPL v3.0 only](LICENSE)에 **7조 추가 조항**([NOTICE](NOTICE))을 더해 배포한다.

- 이 코드를 고치거나 바탕으로 만든 프로그램을 배포하면 그 프로그램도 GPL-3.0으로 소스를 공개해야 한다.
- **"Powered by Dot. Publisher & Dot. Core"** 문구를 프로그램의 정보 화면과 README에 그대로 남겨야 한다 (7조 b).
- 수정판은 다른 이름을 쓰고 Dot Publisher의 수정판임을 밝혀야 하며, 공식 Doteuu 배포처럼 보이게 하면 안 된다 (7조 c).
- "dot.", "Dot Publisher", "Dot. Core", "Doteuu" 이름과 로고의 사용권은 주지 않는다 (7조 e).
- 공식 빌드의 GitHub App 클라이언트 ID는 소스에 없다(`.env`의 `DP_GITHUB_CLIENT_ID`).

Powered by Dot. Publisher & Dot. Core

Designed and developed by Doteuu. Not an official Minecraft product. Not affiliated with Mojang or Microsoft.
