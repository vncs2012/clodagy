# Clodagy 0.56.1 · Respostas em Equipes

Em **Equipes → Conversa**, use **Copiar** para obter a mensagem inteira ou **Ctrl+C** para copiar a seleção. No campo **Continue a conversa…**, use **Ctrl+V**, **Colar** ou o menu do botão direito. Em uma etapa local, a imagem aparece antes de enviar. Use **×** para removê-la. A continuação por SSH aceita somente texto.

![Resposta com imagem, modelo e esforço escolhidos](chat/resposta/anexo.png)

Abra **Modelo** para pesquisar as opções do perfil da etapa. Em **Esforço**, escolha um dos níveis informados pela CLI. O modelo e o esforço ficam salvos na conversa da etapa, inclusive ao abrir a mesma tarefa pelo chat normal. O modelo da equipe salvo na biblioteca permanece igual.

![Pesquisa de modelo no perfil da etapa](chat/resposta/modelos.png)

![Esforço extra alto anunciado pela CLI de teste](chat/resposta/esforco.png)

Enquanto o agente responde, é possível preparar a próxima mensagem. O envio e a alteração de modelo ou esforço ficam disponíveis ao terminar a resposta. **Ctrl+Enter** envia na mesma sessão. Para iniciar outra rodada, use **+ Nova execução**.

## Verificações de 15 de dezembro de 2026

A validação usou perfis descartáveis no Xvfb com área de transferência X11 real. As CLIs Codex e Claude e as máquinas SSH foram simuladas. As opções oferecidas por uma conta real podem variar.

| Teste | Resultado |
|---|---|
| Texto e link | Colar substituiu a seleção. O texto com acentos chegou uma vez, e a cópia da resposta preservou o Markdown. O link em HTML foi convertido para a URL. |
| Captura de tela | O botão Colar importou um PNG de 2,1 MB e o botão × descartou o arquivo. Outra captura entrou por Ctrl+V. A mensagem enviada continha apenas o anexo confirmado. |
| Menu do botão direito | A cópia preservou a seleção. A colagem e o envio de uma imagem sem texto mantiveram a sessão da etapa. |
| Modelo e esforço | A consulta ao catálogo não enviou mensagens. O primeiro envio usou o modelo selecionado e o esforço `xhigh` em ambos os perfis simulados. |
| Continuidade | O segundo envio reutilizou a sessão. Após reabrir, permaneceram o anexo, o histórico e as escolhas da etapa. O rascunho em Tarefas permaneceu intacto. |
| Chat normal | A troca de modelo, a restauração do padrão e o cancelamento da revisão de transferência passaram nas versões 0.56.0 e 0.56.1. |

![Conversa reaberta com a imagem enviada e as escolhas da etapa](chat/resposta/reaberta.png)

No X11, o atalho **Ctrl+V** importou o PNG grande de um aplicativo GTK. No ensaio com o utilitário `xclip`, o mesmo arquivo falhou pelo atalho. Se isso ocorrer, copie a imagem novamente e use **Colar**. O botão consulta os formatos disponíveis antes de ler os dados. A sessão Wayland não foi exercitada neste ensaio.

Passaram 513 testes Rust e 23 cenários gráficos de Equipes, incluindo continuação, histórico, quadro, salas, SSH e sincronização Git. O Clippy passou nos perfis de desenvolvimento e produção. O Ruff verificou os três scripts alterados. O teste com bibliotecas do Ubuntu 22.04 abriu a janela, usou atalhos e encerrou o aplicativo.

SHA-256 do executável Linux x86-64 testado `aed2c73cd15423abfcac754bfe1b84fb4ebc7708b4808a7c454348b57a7d2bbf`.

## Reprodução do teste do editor

Com o binário em `target/release/clodagy`, Python 3, Pillow, Xvfb, xdotool e xclip disponíveis, execute na raiz do projeto.

```sh
python3 scripts/validate_team_continuation.py --editor --out /tmp/clodagy-0561-codex
python3 scripts/validate_team_continuation.py --editor --claude --out /tmp/clodagy-0561-claude
```
