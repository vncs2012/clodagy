# Clodagy 0.54.1 · Andamento da skill na conversa

Em **Equipes → Conversa**, o Clodagy apresenta os relatos do orquestrador ao lado das explicações. Quando o agente informa duas etapas na mesma linha, cada etapa aparece em uma linha própria. Os avisos sem explicação continuam no painel e na aba **Fluxo**.

![Resposta da skill com as explicações de cada etapa](chat/etapas/aguardando.png)

Durante uma continuação, o cabeçalho e a lateral mostram **Respondendo**. A [aba Fluxo](chat/etapas/fluxo.png) reflete as etapas confirmadas pelo agente. O texto provisório pode mudar ou ser descartado antes dessa confirmação. No fim do turno, o cabeçalho volta a mostrar o resultado da rodada.

As mensagens antigas são formatadas ao exibir a conversa, sem editar o texto original ou reproduzir atualizações antigas de progresso. O Clodagy preserva mensagens do usuário, exemplos em código e referências a etapas que não constam no roteiro. [Veja a conversa reaberta](chat/etapas/reaberta.png).

## Verificações de 15 de dezembro de 2026

- O teste de continuação usou uma execução salva de exemplo e dois perfis locais simulando Claude Code e Codex CLI. Dois envios mantiveram o identificador da sessão. **+ Nova execução** continuou sendo uma ação separada.
- Os testes reproduziram avisos com observações, vários avisos na mesma linha e a transição entre modos. A conversa salva manteve as explicações. As etapas 2, 3 e 4 ficaram concluídas e a última etapa informada foi a 5, iniciada. A mensagem anterior no histórico não reposicionou o fluxo.
- A simulação do Claude enviou a prévia em fragmentos. Um teste Rust também enviou o trecho caractere por caractere. Os testes cobriram a interrupção, o descarte de prévia, blocos de código, exemplos literais e conversas sem skill.
- Passaram 499 testes Rust e o Clippy em desenvolvimento e produção. Também passaram os testes gráficos de continuação, navegação em Equipes, chat do projeto, delegação, quadro, convidados e painel móvel. Os testes usaram perfis temporários e Xvfb.

O SHA-256 do executável Linux x86-64 testado é `03ea661c6c97e8ee24704e5bd1e1d6c838b14534e014a0fdc76bba4412791200`.

## Reprodução

Com o executável em `target/release/clodagy`, Python 3, Pillow, Xvfb e xdotool disponíveis, execute na raiz do repositório.

```sh
python3 scripts/validate_team_continuation.py --reports --claude --out /tmp/clodagy-0541-claude
python3 scripts/validate_team_continuation.py --reports --out /tmp/clodagy-0541-codex
```
