/**
 * 把 TaskBoard 打成 MServer 内嵌的安装包：`bundle/<系统>-<架构>.zip`。
 * 后端合成一个 JS 文件；SQLite 模块带原生代码，保持原样，只留本系统的那份。
 * 目录层级与仓库一致，`main.ts` 才能照常找到 `web/dist`。先运行 `pnpm build`。
 */
import { ZipArchive } from 'archiver';
import { build } from 'esbuild';
import { createWriteStream, existsSync, readFileSync, readdirSync, realpathSync, rmSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const TARGETS = ['darwin-arm64', 'darwin-x64', 'win32-x64'];
const server = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const root = dirname(server);
const webDist = join(root, 'web/dist');
const out = join(root, 'bundle');
const sqlite = dirname(createRequire(join(server, 'package.json')).resolve('better-sqlite3/package.json'));

if (!existsSync(join(webDist, 'index.html'))) throw new Error('web/dist 还没有构建，请先运行 pnpm build');

const result = await build({
  entryPoints: [join(server, 'src/main.ts')],
  bundle: true,
  platform: 'node',
  target: 'node22',
  format: 'esm',
  external: ['better-sqlite3'],
  // 打进来的 CommonJS 依赖会 require Node 自带模块
  banner: { js: "import { createRequire as __createRequire } from 'node:module'; const require = __createRequire(import.meta.url);" },
  minifyWhitespace: true,
  minifySyntax: true,
  legalComments: 'none',
  metafile: true,
  write: false,
  absWorkingDir: server,
});

/** 打进后端的每个包及其许可证原文；多数许可证要求随程序附上。 */
function licenses(inputs) {
  const dirs = new Set([sqlite]);
  for (const input of inputs) {
    const file = realpathSync(resolve(server, input));
    const at = file.lastIndexOf(`${sep}node_modules${sep}`);
    if (at < 0) continue;
    const rest = file.slice(at + `${sep}node_modules${sep}`.length).split(sep);
    dirs.add(join(file.slice(0, at), 'node_modules', ...rest.slice(0, rest[0].startsWith('@') ? 2 : 1)));
  }
  return [...dirs].map(dir => {
    const pkg = JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8'));
    const file = readdirSync(dir).find(f => /^(licen[cs]e|copying)/i.test(f));
    const text = file ? readFileSync(join(dir, file), 'utf8').trim() : `License: ${pkg.license ?? 'unknown'}`;
    return { name: `${pkg.name} ${pkg.version}`, text };
  }).sort((a, b) => a.name.localeCompare(b.name, 'en'))
    .map(l => `## ${l.name}\n\n${l.text}\n`).join('\n');
}

function filesIn(dir) {
  return readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter(e => e.isFile())
    .map(e => join(e.parentPath, e.name))
    .sort();
}

const common = [
  ['package.json', `${JSON.stringify({ name: 'taskboard', private: true, type: 'module' }, null, 2)}\n`],
  ['server/dist/main.js', Buffer.from(result.outputFiles[0].contents)],
  ['THIRD-PARTY-LICENSES.md', `# 后端用到的第三方组件\n\n网页部分见 web/dist/licenses.md。\n\n${licenses(Object.keys(result.metafile.inputs))}`],
  ...filesIn(webDist).map(f => [`web/dist/${relative(webDist, f)}`, readFileSync(f)]),
  ...[join(sqlite, 'package.json'), ...filesIn(join(sqlite, 'lib'))]
    .map(f => [`server/node_modules/better-sqlite3/${relative(sqlite, f)}`, readFileSync(f)]),
];

for (const target of TARGETS) {
  const file = join(out, `${target}.zip`);
  rmSync(file, { force: true });
  const native = `prebuilds/${target}.node`;
  const entries = [...common, [`server/node_modules/better-sqlite3/${native}`, readFileSync(join(sqlite, native))]];
  // 时间固定、顺序固定：内容没变，压缩包就一字不差，MServer 靠它判断要不要重新解压
  const zip = new ZipArchive({ zlib: { level: 9 } });
  const done = new Promise((ok, fail) => { zip.on('error', fail); zip.pipe(createWriteStream(file)).on('close', ok).on('error', fail); });
  for (const [name, content] of entries) zip.append(content, { name: name.split(sep).join('/'), date: new Date('2000-01-01T00:00:00Z'), mode: 0o644 });
  await zip.finalize();
  await done;
  console.log(`${relative(root, file)}  ${(zip.pointer() / 1048576).toFixed(1)} MB`);
}
