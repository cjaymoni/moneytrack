// Design-reference only: lets a screen be opened as ?theme=dark or ?theme=light,
// and ?transparency=reduced for the iPhone glass screens.
// Not part of the shipped apps, which read the platform settings.
(function () {
  var params = new URLSearchParams(location.search);
  var theme = params.get('theme');
  if (theme === 'dark' || theme === 'light') document.documentElement.dataset.theme = theme;
  if (params.get('transparency') === 'reduced') document.documentElement.dataset.transparency = 'reduced';
})();
