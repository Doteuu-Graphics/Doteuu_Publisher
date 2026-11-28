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

Designed and developed by Doteuu. Not an official Minecraft product. Not affiliated with Mojang or Microsoft.
