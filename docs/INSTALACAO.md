# Instalar e abrir o Clodagy

O Clodagy organiza conversas, terminais e revisão de mudanças Git por tarefa. Esta distribuição é para Linux x86-64. Baixe o pacote e o `SHA256SUMS` do mesmo lançamento. Na pasta dos downloads, confira se o arquivo aparece com `OK`. [Lançamentos](https://github.com/vncs2012/clodagy/releases)

```sh
sha256sum -c --ignore-missing SHA256SUMS
```

No Ubuntu, instale o `.deb` com `sudo apt install ./clodagy_0.65.0_amd64.deb`. Abra **Clodagy** no menu de aplicativos ou execute `/usr/bin/clodagy`. Para usar a versão portátil, extraia `clodagy-0.65.0-linux-x86_64.tar.gz` e execute `./clodagy` da pasta extraída.

Instale uma CLI compatível como Claude Code, Codex CLI, Antigravity CLI, OpenCode ou Grok Build. Faça o login pela própria CLI quando ela exigir. Clique em **Abrir pasta de projeto**, escolha um perfil e selecione **Configurar tarefa**. Confira a pasta. Use **Iniciar conversa** para escrever no Clodagy ou **Abrir terminal** para trabalhar na própria CLI.

Para conferir a instalação que está no `PATH`, use `command -v clodagy` e `clodagy --help`. Para remover a instalação feita com APT, use `sudo apt remove clodagy`. A remoção preserva as configurações na pasta de usuário.

Em **Preferências → Privacidade**, ative **Ocultar nomes nos avisos do Linux** para omitir nomes nos próximos avisos. A opção já vem ativa em perfis novos. Se você atualizou um perfil existente, confira a preferência. O histórico e as cópias de recuperação permanecem no disco após a desinstalação.

[Documentação e guias ilustrados](https://github.com/vncs2012/clodagy#clodagy) · [Como contribuir](https://github.com/vncs2012/clodagy/blob/main/CONTRIBUTING.md) · [Relatar um problema](https://github.com/vncs2012/clodagy/issues/new/choose)
