// review-monitor 注入脚本（只给 Windows 版的「后台页面」用）。做两件事：
// ① 点通知 / 卡片后，在评价页里定位那条评价并高亮；② 每次页面载入时告诉宿主现在在哪个页面。
// 只读页面、不发请求：评价数据由 Rust 直接请求接口（crates/core/src/http.rs）。
(function () {
  if (window.top !== window) return;          // 只在顶层文档里安装
  if (window.__rm) return;

  const post = (msg) => {
    try { window.ipc.postMessage(JSON.stringify(msg)); } catch (e) { /* 宿主不在时忽略 */ }
  };

  const REVEAL_TAB = { meituan: '美团评价', dianping: '点评评价' };

  window.__rm = {
    // platform: "meituan" | "dianping"。切到对应平台的标签，滚到那条评价并高亮，结果以 kind=reveal 回传
    reveal(platform, id) {
      const label = REVEAL_TAB[platform];
      if (!label) { post({ kind: 'reveal', error: 'bad_platform' }); return; }
      const deadline = Date.now() + 20000;
      let tabDone = false;
      const step = () => {
        // 评价模块在同源 iframe 里
        const f = document.querySelector('iframe[src*="/emis/evaluation/poi"]');
        let d = null; try { d = f && f.contentDocument; } catch (e) {}
        const later = () => Date.now() < deadline && (setTimeout(step, 400), true);
        if (!d || !d.body) { if (!later()) post({ kind: 'reveal', error: 'no_iframe', href: location.href }); return; }
        if (!tabDone) {
          const tab = [...d.querySelectorAll('button')].find(b => b.textContent.trim().startsWith(label));
          if (!tab) { if (!later()) post({ kind: 'reveal', error: 'no_tab' }); return; }
          if (!/active/i.test(tab.className)) tab.click();
          tabDone = true;
          setTimeout(step, 300);
          return;
        }
        const el = d.getElementById('feedback-' + id);
        if (!el) { if (!later()) post({ kind: 'reveal', error: 'not_found' }); return; }
        if (!d.getElementById('__rm_style')) {
          const s = d.createElement('style'); s.id = '__rm_style';
          s.textContent = '.__rm_hl{outline:3px solid #ffc300!important;outline-offset:6px;border-radius:8px;animation:__rm_pulse 1.2s ease-in-out 3}'
            + '@keyframes __rm_pulse{50%{outline-color:rgba(255,195,0,.25)}}';
          d.head.appendChild(s);
        }
        d.querySelectorAll('.__rm_hl').forEach(x => x.classList.remove('__rm_hl'));
        el.classList.add('__rm_hl');
        el.scrollIntoView({ block: 'center' });
        setTimeout(() => el.classList.remove('__rm_hl'), 12000);
        post({ kind: 'reveal' });
      };
      step();
    },
  };

  // 宿主据此知道该去取登录 cookie 了；UA 一并报上，直连请求和网页用同一个
  const report = () => post({ kind: 'nav', href: location.href, ua: navigator.userAgent });
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', report);
  else report();
})();
