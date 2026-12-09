// Runs before the page is drawn: open the right page at once, with no
// slide, so the board does not flash on a phone.
(function () {
  var app = document.getElementById('app');
  var prefs = {};
  try { prefs = JSON.parse(localStorage.getItem('prefs') || '{}'); } catch (e) { /* use defaults */ }
  var board = prefs.board !== false;
  var notes = !!prefs.notes;
  if (window.innerWidth <= 860) {
    var start = prefs.phoneStart || 'chat';
    board = start === 'board';
    notes = start === 'notes';
  }
  app.classList.add('booting');
  app.classList.toggle('board-open', board);
  app.classList.toggle('notes-open', notes);
})();
