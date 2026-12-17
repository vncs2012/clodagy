# Revisão do layout A

O fluxo avaliado é escolher o projeto, abrir uma sessão com o perfil certo e trabalhar no terminal. A revisão preserva as sessões na lateral e reserva o centro da janela para o trabalho. A comparação usa o projeto e a conversa ilustrativa do A original. A janela de revisão mantém seus dados em memória.

| Observação no A original | Mudança a verificar |
| --- | --- |
| O caminho de navegação, o título e a faixa “Terminal” ocupam 215 px antes do conteúdo em 1280 × 800. | Reunir nome, ferramenta e perfil em um cabeçalho, com o terminal imediatamente abaixo. |
| A ação de criar sessão fica no extremo oposto da lista. A lateral não permite trocar o projeto. | Colocar “Nova sessão” junto ao seletor de projeto e preservar a seleção de cada projeto. |
| O diálogo repete Claude Code três vezes. Escolher outro perfil substitui o perfil do exemplo anterior. | Escolher ferramenta, perfil e nome da nova sessão. Manter as sessões anteriores identificáveis. |
| A lista fixa não ajuda a encontrar sessões com nomes parecidos. | Filtrar por nome, ferramenta ou perfil. Usar a dica com o nome completo quando a linha for truncada. |
| O A só apresenta uma sessão por vez. | Oferecer uma divisão sob demanda, com controle para voltar à leitura de um único terminal. |
| O rodapé claro do comparador compete com o prompt. | Manter os controles de revisão numa faixa escura, fora da área da aplicação. |

O teste visual cobre janelas de 1280 × 800, 960 × 640 e 800 × 570. Verificar leitura, foco pelo teclado, nomes extensos, projeto vazio, busca sem resultado, criação de sessão e divisão com pouco espaço. A saída do terminal é ilustrativa.

## Resultado observado

Na janela de 1280 × 800, o conteúdo do terminal começa na coordenada vertical 78 no refinado e 215 no original. A medição usa a primeira linha da superfície de terminal nas capturas da mesma janela, com a mesma fonte e o mesmo rodapé de revisão. Os 137 px se referem ao espaço acima do terminal.

Na janela de 960 × 640, a divisão passa a empilhar os terminais. Em 800 × 570, a lateral pode ser recolhida e o título longo ganha reticências antes do controle de divisão. Passe o ponteiro sobre o título ou a linha para ver o texto completo. Ao selecionar a sessão, o cabeçalho mostra o perfil.

Os contrastes calculados pela luminância relativa das cores da interface foram 6,3 para 1 no subtítulo da sessão selecionada e 9,7 para 1 no texto da ação principal. O item selecionado também tem uma marca na borda. A busca com **Ctrl+K** aceita nome, ferramenta, perfil e comando. **Esc** limpa o filtro. **Ctrl+Alt+T** abre a escolha de ferramenta e perfil.

No teste gráfico, foi criada uma quarta sessão de exemplo com o Claude principal, ao lado da sessão original com `claude-empresa`. A troca de projetos preservou a seleção. A troca de foco entre painéis manteve a posição dos terminais. Foram exercitados também a busca sem resultados, o projeto vazio, o redimensionamento do divisor e o retorno a um terminal.

A avaliação foi feita em Linux/X11 com a build release. A descoberta de CLIs, o desempenho do PTY e o comportamento de TUIs reais são verificações da integração posterior ao aplicativo, depois da escolha visual.

## Comparar novamente

```sh
cargo run --locked --release --example layouts -- --revisar-a
```

Use **Original** e **Refinado** no rodapé, ou **Alt+1** e **Alt+2**. Em **Dividir**, a largura disponível determina se os terminais ficam ao lado ou empilhados. Arraste o separador para ajustar o tamanho e escolha **Reunir** para manter o terminal em foco.

[Visão inicial](refinado.png) · [Dois terminais](dividido.png) · [Escolha de perfil](perfis.png) · [Janela compacta](compacta.png)
