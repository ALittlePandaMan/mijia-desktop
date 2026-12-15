// Compatibility for homepage exports built before the desktop feedback page.
(() => {
 const old = 'https://github.com/ALittlePandaMan/mijia-desktop/issues';
 const url = location.pathname.startsWith('/en/') ? '/feedback/?lang=en' : '/feedback/';
 function update() {
  for (const link of document.querySelectorAll('footer a')) if (link.href === old) link.href = url;
 }
 addEventListener('pageshow', update);
 document.addEventListener('click', e => {
  const link = e.target.closest('footer a');
  if (link?.href === old) link.href = url;
 }, true);
 update();
})();
