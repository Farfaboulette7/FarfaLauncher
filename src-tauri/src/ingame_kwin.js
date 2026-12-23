// Chargé dans KWin (KDE) par ingame.rs : sous Wayland, une fenêtre ne peut ni choisir sa place
// ni prendre le clavier. KWin range donc la colonne du menu à gauche de l'écran du jeu, sur toute
// la hauteur, et l'active ; à sa fermeture, il rend de lui-même la main au jeu.
var jeu = workspace.activeWindow;
/** Colonne à l'écran. */
var menu = null;
/** Fois où le jeu a repris le premier plan depuis l'ouverture : on n'insiste pas sans fin. */
var reprises = 0;

function estMenu(w) {
  return w.pid === __PID__ && w.caption === "__TITRE__";
}

workspace.windowActivated.connect(function (w) {
  if (!w || estMenu(w)) return;
  if (!menu) {
    jeu = w;
    return;
  }
  // Certains jeux Proton redemandent le premier plan dès qu'ils le perdent (Black Ops III, surtout
  // pendant son chargement) : le menu passait derrière. Un autre programme, ou une fenêtre de
  // question du jeu (« Quitter ? »), peut passer devant.
  var duJeu = jeu && (w === jeu || (w.pid === jeu.pid && !w.transient));
  if (duJeu && reprises++ < 50) workspace.activeWindow = menu;
});

workspace.windowRemoved.connect(function (w) {
  if (w === jeu) jeu = null;
  if (w === menu) menu = null;
});

workspace.windowAdded.connect(function (w) {
  if (!estMenu(w)) return;
  menu = w;
  reprises = 0;
  var ecran = (jeu || w).output.geometry;
  w.keepAbove = true;
  w.frameGeometry = { x: ecran.x, y: ecran.y, width: __LARGEUR__, height: ecran.height };
  workspace.activeWindow = w;
});
