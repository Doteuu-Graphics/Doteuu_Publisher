// 친구끼리 하는 서버에 더하면 좋은 모드. 파일은 늘 Modrinth 원본에서 받고, 어디에 둘지는 넣을 때 엔진과 같은 규칙으로 정한다.

export interface Recommended {
  /** Modrinth 프로젝트 ID (이름이 바뀌어도 그대로) */
  id: string;
  slug: string;
  title: string;
  /** 무엇을 해 주는지 */
  why: string;
  /** 넣기 전에 알아야 할 것 */
  note?: string;
  /** Modrinth 표시와 다르게 둘 곳 */
  place?: 'both' | 'server';
  /** 처음부터 골라 둘지 */
  picked: boolean;
}

export const RECOMMENDED: { title: string; mods: Recommended[] }[] = [
  {
    title: '땅과 편의',
    mods: [
      { id: 'gF3BGWvG', slug: 'open-parties-and-claims', title: 'Open Parties and Claims', why: '지도에서 내 땅을 정하고 친구와 마을을 만들어요. 남은 그 땅에서 짓거나 부수지 못해요.', picked: true },
      { id: 'nvQzSEkH', slug: 'jade', title: 'Jade', why: '바라보는 블록과 포켓몬의 이름, 캘 수 있는 도구를 화면 위에 보여 줘요.', picked: true },
      { id: 'O7RBXm3n', slug: 'inventory-profiles-next', title: 'Inventory Profiles Next', why: '가방과 상자를 단추 하나로 정리하고, 잃으면 안 되는 칸을 잠가요.', note: '정리 단축키가 R이라 조합법 보기(REI)와 겹쳐요. 게임의 조작 설정에서 한쪽을 바꿔 주세요.', picked: true },
      { id: 'pZ2wrerK', slug: 'emotecraft', title: 'Emotecraft', why: '손 흔들기, 박수, 춤 같은 몸짓을 해요.', note: '여는 키가 B라 배낭 모드와 겹칠 수 있어요.', place: 'both', picked: true },
      { id: 'tDw1xQja', slug: 'webgui', title: 'WebGUI', why: '게임 안에 폰 같은 화면을 띄워요. 도트 폰 모드가 이것을 써요.', note: '처음 켤 때 화면 엔진을 한 번 내려받아요.', picked: false },
    ],
  },
  {
    title: '서버 관리',
    mods: [
      { id: 'fALzjamp', slug: 'chunky', title: 'Chunky', why: '월드를 미리 만들어 두어 처음 가는 곳에서 끊기지 않아요.', place: 'server', picked: false },
      { id: 'LVN9ygNV', slug: 'ledger', title: 'Ledger', why: '누가 무엇을 부수고 꺼냈는지 남기고, 되돌릴 수 있어요.', picked: false },
    ],
  },
];
