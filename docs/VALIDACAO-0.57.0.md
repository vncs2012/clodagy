# Clodagy 0.57.0 · Aprovações avançadas pelo celular

## Como revisar uma rodada

1. No computador, ative o acesso remoto e marque **Preferências → Acesso remoto → Permitir decisões de equipe pelo celular**. Essa permissão vale até ser desmarcada, o acesso ser desligado ou o Clodagy ser fechado. Quem tiver o link privado do painel poderá decidir pela equipe.
2. Em uma sala de **Chat de equipe**, envie um pedido para a equipe, como `@todos confira os critérios do cadastro`. Para o fluxo nativo, use uma sala com **seu-bugnaldo · Fluxo completo**. As decisões aparecem quando há uma rodada aguardando revisão.
3. Atualize o painel do celular, abra **Pendências**, toque na sala e escolha **Revisar plano** em **Equipes → Fluxo**. Confira o projeto, o pedido, os executores e o efeito da decisão.
4. **Iniciar plano** encaminha as etapas prontas ao computador. **Descartar plano** mantém a sala e o histórico. **Voltar** permite continuar a revisão depois.

![Prévia de uma skill de teste no painel móvel](chat/aprovacoes/skill.png)

### Alcance da aprovação

Na execução nativa, a prévia traz os títulos dos modos e das etapas documentadas. O orquestrador determina o modo pelo pedido. A execução usa as permissões da CLI local. Os caminhos da instalação, o corpo do documento e os scripts locais ficam fora da prévia. Leia a skill no computador antes de autorizá-la se tiver dúvidas sobre suas operações.

A aprovação considera a versão do plano, o `SKILL.md` e os guias Markdown primários que fornecem as etapas. A verificação não abrange scripts, referências secundárias ou serviços externos da skill. Uma mudança no material verificado exige uma nova revisão. Ao detectar a mudança antes de enviar a etapa, o computador interrompe o envio.

As escolhas de modelo e esforço, cartão individual, execução sequencial, checkpoints, compartilhamento de respostas e síntese são conferidas no celular. O computador continua responsável por configurá-las. O compartilhamento envia trechos às etapas dependentes elegíveis. A síntese pode consumir um turno adicional.

Use o computador para autorizar uma pasta ou revisar planos com SSH, pastas isoladas, continuidade de papéis, dados compartilhados do quadro, apoios, referências anexadas, receitas de validação ou importações manuais vinculadas ao arquivo de origem. Prévia indisponível, incompleta ou acima dos limites também exige revisão local. O início de lotes continua no computador.

## Verificações de 15 de dezembro de 2026

| Cenário | Resultado observado |
|---|---|
| Acesso | A permissão começou desligada. O painel indicou que a revisão cabia ao computador. A revogação cancelou decisões abertas. O teste de convidados em dois navegadores confirmou o isolamento e não iniciou turnos. |
| Skill local | O Chromium mostrou a prévia em 390 e 320 px. Na instalação local, conferimos 6 modos e 23 etapas sem iniciar a CLI. As capturas deste documento usam uma skill de exemplo. |
| [Revisão vencida](chat/aprovacoes/alterada.png) | Uma alteração no documento que manteve os títulos invalidou a versão anterior. O painel retirou os botões e a API recusou a versão antiga com HTTP 409. O teste Rust também mudou o texto de um guia mantendo os títulos. |
| Repetição e compatibilidade | Abrir e fechar, descartar e repetir uma decisão não geraram envios extras. O servidor recusou aprovações avançadas sem a versão de revisão exigida. Os fluxos simples continuaram funcionando. |
| [Modelo e esforço](chat/aprovacoes/modelo.png) | A CLI simulada recebeu o modelo escolhido e o esforço `xhigh`. O teste registrou um turno da skill e outro da equipe com modelo explícito. |
| [Cartão e liberação](chat/aprovacoes/liberacao.png) | Ativar compartilhamento e síntese no computador invalidou a prévia anterior. Após a confirmação e a liberação, o segundo papel recebeu o resultado do primeiro. A síntese voltou à sala e o cartão passou a concluído em três turnos simulados. |

Passaram 522 testes Rust, a formatação, o Clippy em desenvolvimento e produção, o Ruff e a verificação de sintaxe JavaScript. Além dos testes móveis, passaram 47 execuções gráficas de Equipes envolvendo editor, continuidade, histórico, salas, quadro, autonomia, SSH, sincronização Git, pareceres, validações e delegação. O teste de compatibilidade abriu a janela, usou atalhos, trocou de tela e encerrou o Clodagy com as bibliotecas do Ubuntu 22.04.

Os testes usaram Xvfb, Chromium, conexão local, perfis temporários e CLIs simuladas. Não houve teste em aparelho físico, conexão externa por Tailscale ou execução de um agente pago.

SHA-256 do executável Linux x86-64 testado `131d93b7f9f4bae1d0341d497c1a731eedbca817c6d641906bd931d1b3ca9819`.

## Reprodução

Com o executável em `target/release/clodagy`, use Python 3, Pillow, Xvfb, xdotool, Node.js e Playwright com Chromium. Execute na raiz do projeto.

```sh
python3 -B scripts/validate_team_mobile_advanced.py --out /tmp/clodagy-057-skill
python3 -B scripts/validate_team_mobile_options.py --out /tmp/clodagy-057-cartao
python3 -B scripts/validate_team_mobile.py --out /tmp/clodagy-057-supervisao
python3 -B scripts/validate_mobile.py --out /tmp/clodagy-057-painel
```
