/** 新建任务时还没有任务可挂的图片：备注里先用 blob: 临时地址占位，任务建好、上传完再换成正式地址。 */

const escape = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** 备注里还在用的暂存图；写了又删掉的不必上传。 */
export const stagedIn = (note: string, staged: ReadonlyMap<string, File>): [string, File][] => [...staged].filter(([src]) => note.includes(src));

/** 去掉备注里引用这些地址的图片 `![…](地址)`。 */
export const withoutImages = (note: string, srcs: readonly string[]): string =>
  srcs.reduce((md, src) => md.replace(new RegExp(`!\\[(?:\\\\.|[^\\]\\\\])*\\]\\(${escape(src)}(?:\\s+"[^"]*")?\\)`, 'g'), ''), note);
