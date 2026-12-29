// Refait les images de l'aide des trophées (src/assets/aide) depuis la version de test, joueurs
// inventés. Mode d'emploi : docs/trophees.md, « Refaire les images de l'aide ». Demande ffmpeg.
import { execFileSync } from "node:child_process";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const SORTIE = join(dirname(fileURLToPath(import.meta.url)), "../../src/assets/aide");
const INSPECTEUR = "127.0.0.1:9333";
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const etat = (corps) => fetch("http://127.0.0.1:8791/test/etat", { method: "POST", body: JSON.stringify(corps) });

// Inspecteur de WebKit : les commandes passent par la cible « page ».
const page = (await (await fetch(`http://${INSPECTEUR}/`)).text()).match(/socket\/[^'"?&]+/);
if (!page) throw new Error("La version de test n'est pas ouverte avec l'inspecteur.");
const ws = new WebSocket(`ws://${INSPECTEUR}/${page[0]}`);
const reponses = new Map();
let numero = 0;
const cible = await new Promise((ok, ko) => {
  ws.onerror = () => ko(new Error("inspecteur injoignable"));
  ws.onmessage = ({ data }) => {
    const m = JSON.parse(data);
    if (m.method === "Target.targetCreated" && m.params.targetInfo.type === "page") ok(m.params.targetInfo.targetId);
    if (m.method !== "Target.dispatchMessageFromTarget") return;
    const r = JSON.parse(m.params.message);
    reponses.get(r.id)?.(r);
    reponses.delete(r.id);
  };
});
const cmd = (method, params = {}) =>
  new Promise((ok, ko) => {
    const id = ++numero;
    const trop = setTimeout(() => ko(new Error(`sans réponse : ${method}`)), 15000);
    reponses.set(id, (r) => (clearTimeout(trop), r.error ? ko(new Error(JSON.stringify(r.error))) : ok(r.result)));
    ws.send(JSON.stringify({ id: 1e6 + id, method: "Target.sendMessageToTarget", params: { targetId: cible, message: JSON.stringify({ id, method, params }) } }));
  });
const js = async (expression) => {
  const r = await cmd("Runtime.evaluate", { expression, returnByValue: true });
  if (r.wasThrown) throw new Error(`${r.result.description ?? ""} dans ${expression.slice(0, 200)}`);
  return r.result.value;
};
const attendre = async (expression) => {
  for (let i = 0; i < 80; i++) {
    if (await js(`!!(${expression})`).catch(() => false)) return;
    await wait(150);
  }
  throw new Error(`jamais vu : ${expression}`);
};

// Élément visible de la page (`el`), dans la dernière fenêtre ouverte s'il y en a une.
const OUTILS = `window.el=(s,t="")=>{const r=[...document.querySelectorAll("[aria-modal='true']")].pop()||document;
  return [...r.querySelectorAll(s)].filter(e=>e.offsetParent&&e.textContent.replace(/\\s+/g," ").trim().startsWith(t))[0]};1`;
const el = (selecteur, texte = "") => `el(${JSON.stringify(selecteur)},${JSON.stringify(texte)})`;
const clic = async (selecteur, texte) => {
  await attendre(el(selecteur, texte));
  await js(`${el(selecteur, texte)}.click()`);
  await wait(500);
};
const joueur = async (i) => {
  await etat({ joueur: i });
  await js("window.__avant=1");
  await cmd("Page.reload");
  await attendre("!window.__avant && document.querySelector('.lib-user')");
  await js(`document.querySelector(".intro")?.click()`);
  await attendre("!document.querySelector('.intro')");
  await js(OUTILS);
  await js(`document.getElementById("root").style.maxWidth="900px"`); // l'aide affiche les images sur 860 px
  await wait(800);
};
const onglet = async (partie) => {
  await clic("nav.lib-tabs button", "Trophées");
  await clic(".trophies .gd-subtabs button", partie);
};
const remplir = (selecteur, valeur) =>
  js(`(()=>{const e=${el(selecteur)};Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),"value").set.call(e,${JSON.stringify(valeur)});e.dispatchEvent(new Event("input",{bubbles:true}))})()`);

/** Encadre et numérote chaque repère (un élément, ou plusieurs dans un même cadre), puis enregistre
 *  la partie de l'écran qui couvre `zone`, plus `marge`. */
async function image(nom, zone, reperes, marge = 0) {
  await js("document.activeElement?.blur()");
  await wait(700);
  const cadre = await js(`(()=>{
    const autour=(l,m)=>{const r=l.map(e=>e.getBoundingClientRect());const x=Math.min(...r.map(a=>a.left))-m,y=Math.min(...r.map(a=>a.top))-m;
      return {x,y,w:Math.max(...r.map(a=>a.right))+m-x,h:Math.max(...r.map(a=>a.bottom))+m-y}};
    [${reperes.map((r) => `[${r.join(",")}]`).join(",")}].forEach((l,i)=>{const a=autour(l,5);const d=document.createElement("div");d.className="repere";
      d.style.cssText="position:fixed;z-index:9999;pointer-events:none;box-sizing:border-box;border:3px solid #b3261e;left:"+a.x+"px;top:"+a.y+"px;width:"+a.w+"px;height:"+a.h+"px";
      const n=document.createElement("span");n.textContent=i+1;
      n.style.cssText="position:absolute;left:-16px;top:-16px;width:30px;height:30px;border-radius:50%;display:grid;place-items:center;font:700 18px sans-serif;color:#fff;background:#b3261e";
      d.append(n);document.body.append(d)});
    const z=autour([${zone.join(",")}],${marge}),x=Math.max(0,z.x),y=Math.max(0,z.y);
    return {x,y,width:Math.min(innerWidth,z.x+z.w)-x,height:Math.min(innerHeight,z.y+z.h)-y}})()`);
  await wait(150);
  const { dataURL } = await cmd("Page.snapshotRect", { ...cadre, coordinateSystem: "Viewport" });
  await js(`document.querySelectorAll(".repere").forEach(e=>e.remove())`);
  execFileSync("ffmpeg", ["-v", "error", "-y", "-i", "-", "-c:v", "libwebp", "-quality", "82", join(SORTIE, `${nom}.webp`)], { input: Buffer.from(dataURL.split(",")[1], "base64") });
  console.log(nom, Math.round(cadre.width), "x", Math.round(cadre.height));
}

const FENETRE = [el(".dialog")];
const action = (texte) => el(".dialog-actions button", texte);
await cmd("Runtime.enable");
await etat({ raz: true, coupe: false, trophees: "tous" });

await joueur(2);
await onglet("Tous");
await clic(".trophies button", "Sans tomber une seule fois");
await image("trophee", FENETRE, [[el(".trophy-full")], [action("Demander")]]);
await clic(".dialog-actions button", "Demander la validation");
await attendre(el(".shot-pick img"));
await clic(".shot-pick");
await remplir("textarea", "Du premier coup !");
await image("demande", FENETRE, [[el(".shot-pick")], [el("textarea")], [action("Demander")]]);

await joueur(2);
await onglet("Mes trophées");
const refusee = el(".trophies li", "AMoon");
await js(`${refusee}.scrollIntoView({block:"center"})`);
await image("suivi", [el(".trophies li", "Kino der Toten"), refusee, el(".trophies li", "SPlus vite")], [[el(".trophies li", "Kino der Toten")], [refusee]], 26);
await clic(".trophies button", "ObtenuADer Eisendrache"); // étiquette de la photo, rang, puis titre
await clic(".dialog-actions button", "Régler le cadre");
await image("cadre", FENETRE, [[el(".trophy-stage")], [el(".trophy-moves")]]);

await joueur(2);
await onglet("Mes créations");
const demande = el(".trophies .inbox-item", "D");
if (await js(el(".lib-msg--row button", "Fermer") + "?1:0")) await clic(".lib-msg--row button", "Fermer");
await js("scrollTo(0,0)");
await image("valider", [el("nav.lib-tabs"), demande], [[el(".lib-tab-new")], [`${demande}.querySelector("img")`], [`[...${demande}.querySelectorAll("button")].find(b=>b.textContent.includes("Valider"))`, `[...${demande}.querySelectorAll("button")].find(b=>b.textContent.includes("Refuser"))`]], 14);
const proposee = el(".trophies .inbox-item", "CLe tour du monde");
const corriger = el(".trophies .inbox-item", "Être très fort");
await js(`${corriger}.scrollIntoView({block:"center"})`);
await image("propositions", [proposee, corriger], [[proposee], [corriger]], 26);

await onglet("Mes créations");
await clic(".trophies button", "Proposer un trophée");
await remplir("input[type=search]", "Jeu factice 2");
await clic(".dialog button", "Jeu factice 2");
await remplir("input.n-input:not([type=search])", "Le saut de la foi");
await remplir("textarea", "Sautez du clocher et atterrissez dans le foin. La photo montre le vol.");
await clic(".dialog .rank-pick", "B");
await image("proposer", FENETRE, [[el(".trophy-picked")], [`${el("input.n-input:not([type=search])")}.closest(".n-field")`, `${el("textarea")}.closest(".n-field")`], [`${el(".rank-pick")}.closest("fieldset")`], [el(".dialog button", "Proposer")]]);

await joueur(2);
await clic("nav.lib-tabs button", "Bibliothèque");
await remplir("input[type=search]", "Jeu factice 2");
await wait(900);
await clic(".card", "Jeu factice 2");
await clic(".gd-tab", "Captures");
await attendre(el(".gd-shots img"));
const capture = `[...document.querySelectorAll(".gd-shots .shot")].find(e=>e.textContent.includes("Proposer pour"))`;
await image("captures", [el(".shots-head"), capture], [[el(".shots-tools button", "Importer")], [`${capture}.querySelector(".n-link")`]], 14);
ws.close();
process.exit(0);
