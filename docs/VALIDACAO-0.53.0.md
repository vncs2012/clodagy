# Clodagy 0.53.0 · Equipes em uma só tela

Em 15 de dezembro de 2026, o teste abriu uma execução concluída de **seu-bugnaldo · Fluxo completo** com **Ctrl+Alt+E**. A tela mostrou a conversa, os sete papéis declarados pela skill de teste e o progresso das três etapas. A abertura preservou a execução do projeto sem criar uma sala.

![Conversa, papéis do seu-bugnaldo e painel da rodada](chat/equipes-unificadas/execucao.png)

## Onde encontrar cada recurso

| Ação | Resultado verificado |
|---|---|
| Abrir [Fluxo](chat/equipes-unificadas/fluxo.png) | O diagrama do SKILL.md continua acessível ao lado dos agentes. Os papéis declarados podem aparecer mesmo quando não há uma conversa registrada para cada um. |
| Alternar entre [Atividade](chat/equipes-unificadas/atividade.png) e [Histórico](chat/equipes-unificadas/historico.png) | É possível consultar a rodada atual e a anterior sem sair de Equipes. |
| Escrever um novo pedido e pressionar Ctrl+Enter | O objetivo aparece no formulário de nova execução. Voltar preserva a execução anterior. |
| Escolher **Quadro e autonomia** e **Criar sala com quadro** | Uma sala separada recebe o [cartão](chat/equipes-unificadas/quadro.png). O fluxo do projeto permanece disponível na lateral. |
| Preparar uma rodada da skill e [descartar o plano](chat/equipes-unificadas/revisao.png) | O cartão permanece em **A fazer**. A criação da sala, a navegação e a revisão inteira geraram zero turnos de agente. |
| Reabrir o programa e reduzir a janela para [750 × 710](chat/equipes-unificadas/compacto.png) | A execução, a resposta salva, o histórico e o cartão persistiram. **Grupos e agentes** dá acesso à lateral em janelas estreitas. |

Em salas do tipo **Fluxo completo**, os cartões da skill passam por revisão manual. Para lotes automáticos, escolha uma equipe com papéis independentes. **Pelo celular** abre as preferências. O acesso remoto e a autorização para decidir continuam sob controle do usuário.

## Cobertura

- Passaram 488 testes de Rust, incluindo os marcados como ignorados. A formatação, o Clippy nos dois perfis, o Ruff nos roteiros verificados e a análise de sintaxe do JavaScript passaram.
- No executável de produção, passaram 19 cenários de conversa, três de quadro e 11 de autonomia. Outros ensaios cobriram o fluxo salvo, os sete casos de execução de projeto, importação de skill, editor visual e troca de equipes nos temas claro e escuro, concorrência, limites, correções e conhecimento de projeto.
- O Chromium validou acompanhamento, decisões, revogação da autorização, parada de lote e cancelamento durante a espera. O teste de API acompanhou uma consulta entre agentes.
- A janela abriu com as bibliotecas X11 e glibc do Ubuntu 22.04. A maior versão de símbolo exigida é GLIBC_2.35.

Os ensaios usaram Xvfb, perfis temporários, conversas simuladas e serviços locais. As capturas mostram um projeto fictício. Os testes não executaram uma tarefa real do GALES nem usaram credenciais de provedores.

SHA-256 do executável Linux x86-64 testado `4220a745ff31ab6048a72582b8d5a600f0ea7d637ee4ea7955ba6c2ae02600b6`.

## Reprodução do cenário principal

Com o binário em `target/release/clodagy`, use Python 3, Pillow, Xvfb e xdotool para o teste de interface. Os testes móveis também usam Node.js, Playwright e Chromium.

```sh
python3 -B scripts/validate_team_workspace.py --out /tmp/clodagy-equipes
python3 -B scripts/validate_team_mobile.py --out /tmp/clodagy-supervisao
python3 -B scripts/validate_mobile.py --out /tmp/clodagy-mobile
python3 -B scripts/validate_mobile.py --delegation
python3 -B scripts/validate_distribution.py dist/clodagy_0.53.0_amd64.deb dist/clodagy-0.53.0-linux-x86_64.tar.gz
```
