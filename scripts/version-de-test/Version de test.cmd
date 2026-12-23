@echo off
rem Version de test : donnees fictives, rien n est envoye au vrai serveur
py "%~dp0lancer.py"
if errorlevel 1 pause
