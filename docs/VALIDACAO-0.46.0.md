# Clodagy 0.46.0 · Editor visual de equipes

O [guia do editor](../README.md#editor-visual-de-equipes) explica como montar o fluxo. Os testes usaram Linux x86-64, telas X11 virtuais, perfis descartáveis e CLIs simuladas. Nenhuma solicitação foi enviada a um provedor real.

![Equipe com revisão e testes em paralelo e entrega com liberação manual](chat/editor/diagrama.png)

## O que foi verificado

| Cenário | Resultado |
|---|---|
| [Edição da equipe](chat/editor/rascunho.png) | Adicionar e remover uma etapa, editar a função e alternar entre o editor e o formulário preservaram o rascunho. O teste conferiu que nenhuma execução foi iniciada. |
| Dependências | O teste removeu e refez uma ligação, desfez e refez a edição e acrescentou Triagem como dependência direta de Entrega. Os testes em Rust verificaram a renumeração das etapas e a preservação dos perfis ao ligar uma etapa posterior a uma anterior. |
| [Ciclo recusado](chat/editor/ciclo.png) | Uma ligação que faria uma etapa depender de si mesma pelo caminho inverso foi recusada. O plano válido permaneceu disponível. |
| [Reabertura](chat/editor/reabertura.png) | Depois de salvar e reiniciar, as posições relativas e as dependências foram recuperadas. Em uma equipe de quatro etapas, o teste também conferiu função, parecer obrigatório, liberação manual e ocultação de respostas anteriores. |
| [Execução do fluxo salvo](chat/editor/execucao.png) | Enquanto a CLI de Triagem aguardava, nenhuma outra etapa recebeu instruções. Depois da liberação, Conferência e Entrega concluíram na sequência. O plano executado continha as duas dependências de Entrega. |
| [Janela compacta](chat/editor/compacto.png) e [oito agentes](chat/editor/oito.png) | O editor foi exercitado nos temas claro e escuro. As verificações incluíram arraste, zoom, enquadramento e seleção de cartões. |

O modelo salvo guarda as posições dos cartões. Zoom e enquadramento valem para a edição atual. O acompanhamento de uma execução usa o diagrama próprio do fluxo. O limite continua sendo de oito etapas por equipe.

## Verificações técnicas

- Passaram 390 testes Rust, incluindo os testes marcados para execução explícita. Também passaram a formatação, o Clippy com avisos tratados como erro e o Ruff do novo script.
- As regressões incluíram importação da skill local, fluxo clássico, pipelines, filas, cancelamento, retomada, limites de consumo, memória por papel e paralelismo. A automação de integração Git perdeu o clique de autorização em duas execuções simultâneas com outros testes. O teste passou depois de atualizar a posição do botão após a captura da janela. Ele verifica que o destino continua intacto até a confirmação.
- A instalação, reinstalação e remoção do pacote Debian foram conferidas em uma raiz temporária. A verificação incluiu o menu, o ícone, a documentação e a preservação do perfil.
- O executável Linux x86-64 testado tem SHA-256 `b70b903893d86785285c9b97a92f3d8434460a6b82a5f3298b3bb633465c9e8b`. Os hashes dos pacotes ficam em `dist/SHA256SUMS`.

## Como repetir

Use o código-fonte com Rust, Git, Xvfb, xdotool, Python 3 e Pillow. O teste de interface usa pastas temporárias e salva as capturas no diretório indicado por `--out`.

```bash
cargo test --release --locked -- --include-ignored
cargo clippy --release --locked --all-targets -- -D warnings
cargo build --release --locked
python3 scripts/validate_team_editor.py --theme both --out /tmp/clodagy-editor
```
