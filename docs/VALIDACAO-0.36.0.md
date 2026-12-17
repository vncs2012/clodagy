# Clodagy 0.36.0 · Equipes a partir de skills

Abra uma conversa e use **Ctrl+Alt+E → Importar skill…**. O [guia de importação](../README.md#montar-uma-equipe-a-partir-de-uma-skill) descreve os formatos e as permissões.

## Importação local

Com uma cópia da `seu-bugnaldo` no perfil temporário, o Clodagy identificou sete papéis, cada um com definições para Codex, Claude Code e Antigravity. A prévia de [implementação](chat/equipes-skills/implementacao.png) reuniu um desenvolvedor, a preparação do roteiro de QA, os testes e a validação funcional. No cenário de alto risco, a triagem veio primeiro e a revisão entrou em paralelo com os testes.

![Prévia de alto risco com seis etapas e Sol médio selecionado para a revisão](chat/equipes-skills/alto-risco.png)

A automação verificou o cancelamento da prévia, a recuperação do rascunho anterior, a escolha de Sol médio, as dependências, as instruções longas e a ausência de envios ao importar e salvar. A reimportação criou uma segunda equipe de [QA funcional](chat/equipes-skills/qa-claro.png) e preservou a primeira. A execução usou duas conversas de Codex simulado. Somente a segunda recebeu a [referência digitada ao liberar a etapa](chat/equipes-skills/liberar.png). Com compartilhamento desligado, a primeira resposta ficou fora do pedido da segunda. Um teste específico conferiu o isolamento da revisão com o compartilhamento ligado.

O cenário escuro usou os arquivos de definição da skill. O cenário claro usou dados sintéticos com os mesmos sete papéis. Os testes rodaram em X11 virtual e pastas descartáveis. Não houve operação no GitLab nem execução dos scripts da skill.

## Sugestão assistida

O Claude Code instalado recebeu uma skill fictícia depois da confirmação na interface. Um servidor HTTP local respondeu com uma [proposta de duas etapas](chat/equipes-skills/sugestao.png). O teste conferiu uma única requisição de geração sem ferramentas, sem o nome da conversa de teste e sem os perfis da outra skill. O Clodagy guardou Codex como executor e exigiu liberação nas duas etapas. Nenhum executor iniciou durante a importação.

O ensaio não mede a qualidade das sugestões de um modelo real, a disponibilidade dos modelos em cada conta ou a autenticação em provedores externos. Importar instruções não instala as permissões dos agentes definidos na skill.

## Verificações

- A suíte Rust cobre leitura, limites, links, dependências, respostas inválidas, cancelamento, compatibilidade com equipes já salvas e isolamento dos pedidos.
- Passaram 12 cenários de regressão em X11, incluindo equipes, falha, interrupção, cancelamento, reinício, liberação manual, concorrência, delegação, escolha de modelo e abertura com bibliotecas do Ubuntu 22.04.
- As duas distribuições para Linux x86-64 usam o mesmo executável, com símbolo máximo de glibc 2.35. O teste de distribuição usa uma raiz e um banco de pacotes temporários. Veja o [guia dos pacotes](../README.md#instalação-no-linux-x86-64).

## Reprodução no repositório

Os testes gráficos requerem Xvfb, xdotool e Pillow. O último comando também requer uma versão compatível do Claude Code no PATH e usa apenas um provedor simulado no próprio computador.

```sh
cargo fmt --all --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked -- --include-ignored
cargo build --locked --release
xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/validate_team_import.py
xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/validate_team_import.py --light
xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/validate_team_import.py --claude
```

Com uma instalação confiável da `seu-bugnaldo`, acrescente `--skill /caminho/da/seu-bugnaldo` ao primeiro teste gráfico para exercitar os perfis locais com executores simulados. A opção `--out /tmp/clodagy-importacao` guarda as capturas. Elas podem exibir nomes e trechos de instruções.
