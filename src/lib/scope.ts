/** 비교용 정규화: 구분자 통일, 소문자, 끝 구분자 제거 ("C:\\" → "c:"). */
function norm(path: string): string {
  return path.replace(/\//g, "\\").toLowerCase().replace(/\\+$/, "");
}

/** child가 parent와 같거나 그 하위 경로인지. */
export function isWithin(child: string, parent: string): boolean {
  const c = norm(child);
  const p = norm(parent);
  return c === p || c.startsWith(`${p}\\`);
}

function isDrive(root: string, drives: string[]): boolean {
  return drives.some((d) => norm(d) === norm(root));
}

/** 드라이브 선택/해제. 켜면 그 드라이브에 이미 포함되는 폴더는 정리한다. */
export function toggleDrive(roots: string[], mount: string): string[] {
  if (roots.some((r) => norm(r) === norm(mount)))
    return roots.filter((r) => norm(r) !== norm(mount));
  return [...roots.filter((r) => !isWithin(r, mount)), mount];
}

/**
 * 폴더 추가. 폴더를 고르는 것은 범위를 좁히려는 뜻이므로 드라이브 전체 선택은 해제한다.
 * (드라이브도 함께 원하면 다시 누르면 된다.) 이미 고른 폴더의 하위는 추가하지 않는다.
 */
export function addFolders(
  roots: string[],
  picked: string[],
  drives: string[],
): string[] {
  let next = roots.filter((r) => !isDrive(r, drives));
  for (const p of picked) {
    if (next.some((r) => isWithin(p, r))) continue;
    next = [...next.filter((r) => !isWithin(r, p)), p];
  }
  return next;
}

export function folderRoots(roots: string[], drives: string[]): string[] {
  return roots.filter((r) => !isDrive(r, drives));
}

/** 예외 목록 때문에 통째로 건너뛰게 되는 폴더인지. */
export function excludedBy(
  root: string,
  exclusions: string[],
): string | undefined {
  return exclusions.find((e) => e.trim() !== "" && isWithin(root, e));
}
