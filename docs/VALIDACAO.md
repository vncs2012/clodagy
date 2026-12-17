# Validação da build Linux 0.1.0

Para a versão 0.4.0, consulte [a validação do chat](CONVERSA.md) e [as medições](medicoes-0.4.0.json). Para a versão 0.2.0, consulte [o relatório de perfis e interface](PERFIS.md).

Em 1 de dezembro de 2026, o Clodagy abriu Codex CLI 0.172.0 e Claude Code 2.1.332 em dois terminais nativos, com seus processos identificados por PID. A captura mostra os menus produzidos pelas instalações locais durante o ensaio.

![Codex e Claude Code executando em painéis divididos](agentes.png)

## Ambiente e método

O diretório inicial estava vazio. O ambiente de desenvolvimento apresentou Ubuntu 26.04.1 LTS, Linux 7.0.0-44-generic x86-64, zsh, AMD Ryzen 7 7735HS, 16 CPUs lógicas e aproximadamente 30 GiB de RAM. Rust e Cargo foram preparados em um diretório temporário. A build release usa Rust 1.93.1 e Cargo.lock. O executável tem 11.305.248 bytes. A tabela de símbolos inclui GLIBC_2.43. Para distribuições com glibc anterior, compile no ambiente de destino.

A janela de 1130 × 740 foi aberta em Xvfb de 1360 × 850, com OpenGL por software, `LIBGL_ALWAYS_SOFTWARE=1` e `LP_NUM_THREADS=2`. O teste dirigiu a janela real com xdotool, usou o clipboard X11 e inspecionou as capturas de tela. Os projetos e os diretórios de configuração dos agentes eram temporários. Nenhum prompt foi enviado a um modelo. As instalações identificadas descrevem este ambiente de validação.

A PSS vem de `/proc/PID/smaps_rollup`. O grupo do aplicativo inclui a janela e os supervisores das sessões. O grupo das CLIs inclui os programas e seus descendentes. O total é o máximo da soma observado na mesma amostra. Xvfb e o coletor estão fora da árvore medida.

A CPU corresponde à diferença dos ticks de usuário e sistema de cada PID e instante de criação, com amostras a cada cerca de 200 ms. 100% equivale a um núcleo. As janelas duraram de 2,05 a 4,17 segundos. 0,00% significa que nenhum tick foi observado na janela. Um subprocesso que nasce e termina inteiramente entre duas amostras pode escapar à medição.

## Resultados

| Carga | Sessões | PSS app (MiB) | PSS CLIs (MiB) | PSS total (MiB) | CPU app | CPU CLIs | CPU total |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Sem sessões | 0 | 65,52 | 0,00 | 65,52 | 0,00% | 0,00% | 0,00% |
| Uma CLI de teste em repouso | 1 | 68,29 | 7,78 | 76,07 | 0,00% | 0,00% | 0,00% |
| Quatro CLIs em repouso | 4 | 73,60 | 26,29 | 99,89 | 0,00% | 0,00% | 0,00% |
| Rajada de saída | 4 | 75,99 | 26,35 | 102,34 | 116,65% | 8,04% | 124,69% |
| Após oito ciclos de abertura e fechamento | 4 | 76,09 | 26,35 | 102,44 | 0,00% | 0,00% | 0,00% |
| Repouso após uso | 4 | 73,40 | 29,91 | 103,31 | 0,00% | 0,00% | 0,00% |
| Reaberto com layout salvo | 0 | 58,33 | 0,00 | 58,33 | 0,00% | 0,00% | 0,00% |
| Codex no menu inicial | 1 | 60,28 | 232,72 | 293,00 | 0,00% | 22,39% | 22,39% |
| Codex e Claude Code nos menus iniciais | 2 | 63,59 | 378,07 | 441,66 | 0,00% | 2,71% | 2,71% |

A carga sintética usou processos locais Python 3.14 com um programa de terminal que lê do PTY, abre a tela alternativa e espera confirmação. Na rajada, uma das quatro sessões escreveu 14.942.208 bytes, em 262.144 linhas. A janela de CPU foi medida durante a produção desses dados. O histórico estava limitado a 2.000 linhas por sessão. O teste abriu e fechou oito sessões adicionais, deixou as quatro originais abertas e mediu novamente após 15 segundos sem interação. No último repouso havia também um descendente de teste aguardando sinal.

A rajada foi o cenário mais caro para o aplicativo. O desenho agrupado e o intervalo de atualização reduziram o trabalho observado em relação ao protótipo que desenhava caractere por caractere. Os dados descrevem uma execução de cada cenário em renderização por software. Não houve comparação de consumo com T3 Code, Orca, ZapFast ou Spotifast. [Amostras agregadas e identificação do binário](medicoes.json)

## Comportamento exercitado

| Verificação | Evidência |
| --- | --- |
| Terminal antes do espaço de trabalho | O primeiro protótipo nativo abriu um shell local, recebeu comandos pelo teclado e confirmou o diretório e as dimensões de 29 linhas × 78 colunas. Em seguida abriu o menu oficial do Codex. |
| Descoberta real | Os caminhos de Codex e Claude apontaram para os executáveis instalados. A tela mostrou os destinos dos links e as versões. Gemini não foi localizado na busca do ensaio. O candidato OpenCode via Snap falhou na verificação e ficou indisponível. |
| Cadastro manual | O ensaio preencheu nome, caminho para o executável local cat e lista de argumentos no formulário, iniciou o programa e verificou o PID pelo procfs. Ao remover o link temporário e tentar abrir outra sessão, verificou a ausência de processo e o diagnóstico na aba. |
| Diretório e argumentos | O programa de teste observou a pasta canônica, um argumento contendo espaços e um argumento vazio preservado. |
| Interatividade | Confirmação digitada, seta, SIGINT via Ctrl+C, mouse SGR, tela alternativa, texto colorido, seleção por arraste, cópia pelo clipboard e colagem delimitada de duas linhas com acentos. |
| Isolamento | Uma tecla enviada ao segundo terminal chegou só ao PID correspondente. A abertura de outro projeto pelo seletor e o retorno ao primeiro preservaram o processo. |
| Abas e painéis | Quatro terminais simultâneos, uma divisão à direita e outra abaixo. O programa observou SIGWINCH e alteração de colunas. Os PIDs originais sobreviveram à divisão e ao redimensionamento da janela. Um segundo ensaio inverteu a ordem das abas por arraste e conferiu seus PIDs. |
| Fechamento | O diálogo informou as sessões ativas. Depois da confirmação, os quatro processos e um descendente que executou setsid e ignorou SIGTERM deixaram o procfs. |
| Restauração | Depois de reabrir a janela, os projetos, cadastros, IDs, aba ativa e divisões voltaram. A janela não tinha processos filhos de sessões. O ensaio adicional também renomeou uma aba e confirmou o seu nome e o tema claro depois de fechar e reabrir. |
| Ferramentas de desenvolvimento | Seis testes Rust passaram, incluindo round-trip do layout e dos atalhos de terminal. `cargo fmt --check` e Clippy em release com avisos tratados como erros passaram. |

## Reprodução

No checkout, compile com `cargo build --release --locked`. Para o ensaio gráfico, use Xvfb, xauth, xdotool, xclip e Python 3 com Pillow. O coletor cria e remove seu próprio diretório temporário. Os argumentos `--codex` e `--claude` são opcionais e apontam para instalações existentes. O cenário com Claude é executado junto com Codex. Ao omitir os dois argumentos, o coletor usa o programa Python de teste e o cat local.

```sh
LIBGL_ALWAYS_SOFTWARE=1 LP_NUM_THREADS=2 xvfb-run -a -s '-screen 0 1360x850x24' \
  /usr/bin/python3 scripts/validate_linux.py --out /tmp/clodagy-medicoes \
  --codex "$(command -v codex)" --claude "$(command -v claude)"
```

O ensaio genérico também passou sem expor Codex ou Claude no perfil de testes. Para repetir apenas o ensaio adicional de organização, use o mesmo comando com `--layout-only`.

## Limites desta entrega

- O alvo validado é Linux x86-64 em X11. Wayland, outras distribuições, Windows e macOS continuam pendentes. O gerenciamento de processos usa recursos específicos do Linux.
- A validação com agentes reais cobre inicialização, coexistência e interação com menus. Login completo, inferência autenticada, aprovação de ações reais e retomada de uma conversa já gravada não foram exercitados. O Clodagy preserva os fluxos das CLIs e só exibe a retomada quando reconhece o recurso na ajuda local.
- O terminal prioriza interfaces de texto. Gráficos inline, imagens, o protocolo de teclado Kitty e cobertura completa de IMEs ou de todos os alfabetos ficam fora da cobertura desta versão. O renderer usa as fontes incorporadas do egui.
- O histórico termina com o processo. Uma aba de processo encerrado conserva sua última tela enquanto aberta. A reabertura do aplicativo recupera somente a organização.
- A medição da rajada ainda ultrapassou um núcleo em OpenGL por software. Os próximos ensaios mais informativos são uma sessão Wayland com GPU física, carga longa com rajadas repetidas e um fluxo autenticado com cada ferramenta que se pretenda declarar compatível.
