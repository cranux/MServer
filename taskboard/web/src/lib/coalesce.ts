/** 把一个异步刷新收成「同时只跑一个」：跑着时再被叫，只记一笔，结束后补跑一次。
 *  触发再密（SSE 事件连发），在途最多一个、排队最多一个，结果按发出顺序落地；最后一次触发之后一定有一次完整运行。
 *  run 自己处理错误（失败也会照常补跑）。 */
export function coalesce(run: () => Promise<void>): () => void {
  let running = false;
  let again = false;
  const start = () => {
    running = true;
    void run().finally(() => {
      running = false;
      if (again) { again = false; start(); }
    });
  };
  return () => { if (running) again = true; else start(); };
}
